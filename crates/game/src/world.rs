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
use crate::content::{self, Make, Place, SetPiece, Who};
use crate::geom::{Aabb2, Footprint, Vec2, Vec3, facing, finite};
use crate::item::Material;
use crate::rng::Rng;
use crate::stats::Class;

/// Metres along each side of a chunk.
pub const CHUNK: f32 = 32.0;
/// Towns along the road. The wild goes on past the last.
pub const MAX_TOWNS: usize = 1000;
/// A town's palisade.
pub const TOWN_RADIUS: f32 = 22.0;
/// How far a town has come along: each further down the road is built
/// grander than the last.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Stage {
    /// Plaster cottages behind a log palisade.
    Hamlet,
    /// More and bigger houses, a taller palisade.
    Village,
    /// Brick houses of two storeys inside stone walls with towers.
    Town,
    /// Tall stone houses under slate, high walls, more towers.
    City,
}

impl Stage {
    /// Town `n`'s, counting from the first.
    pub fn of(n: usize) -> Stage {
        match n {
            0..=1 => Stage::Hamlet,
            2..=4 => Stage::Village,
            5..=9 => Stage::Town,
            _ => Stage::City,
        }
    }

    /// Whether its walls are stone, not logs.
    pub fn stone(self) -> bool {
        self >= Stage::Town
    }
}

/// Within this of a town's centre counts as in town.
pub const TOWN_SAFE: f32 = 20.0;
pub const ROAD_WIDTH: f32 = 4.0;
/// The guardian's lair lies this far out from its town's centre, on the road in.
/// Metres between a gate's planks: narrower than a body.
const GATE_STEP: f32 = 0.6;
pub const LAIR_OUT: f32 = 40.0;
/// Upper bound on props in one chunk, enforced on decode.
pub const MAX_PROPS: usize = 1024;
/// Metres between a chunk's height samples.
pub const HEIGHT_STEP: f32 = 2.0;
/// Height samples along each side of a chunk. The last row and column sit
/// on the next chunk's first, so neighbours meet without a seam.
pub const HEIGHT_SIDE: usize = 17;
pub const MAX_HEIGHT: f32 = 40.0;
/// Half a river's width, between its banks.
pub const RIVER_HALF: f32 = 12.0;
/// How far a river's bank slopes down to its bed.
const RIVER_BANK: f32 = 8.0;
/// A river runs this far each way from where it crosses the road.
const RIVER_REACH: f32 = 160.0;
/// How far below its surface a river's bed lies.
const RIVER_DEPTH: f32 = 2.6;
/// A cave's walls stand this far from the road.
const CAVE_FLOOR: f32 = 13.0;
/// A valley leg's road climbs to a cliff top this high, falls to a valley
/// floor, and goes on from a lower far rim.
const VALLEY_NEAR: f32 = 28.0;
const VALLEY_FLOOR: f32 = 1.0;
const VALLEY_FAR: f32 = 16.0;
/// A valley leg runs this much longer than another, so its road climbs
/// to the cliff top as gently as any road.
const VALLEY_STRETCH: f32 = 1.35;
/// The road starts its climb this far from a town's centre, and tops out
/// this far short of the rim.
const VALLEY_SETTLE: f32 = 30.0;
const VALLEY_TOP: f32 = 4.0;
/// From the valley's middle along the road to the top of either wall, and
/// to its foot: the walls are cliffs a step short of sheer.
const VALLEY_RIM: f32 = 26.0;
const VALLEY_FOOT: f32 = 21.0;
/// Out from the road, the valley runs this far before the land closes it.
const VALLEY_REACH: f32 = 120.0;
/// Heroes this near a valley's rack take a robe from it, across the road.
pub const RACK_REACH: f32 = 10.0;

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

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Biome {
    Meadow,
    Forest,
    Hills,
    Marsh,
    Snow,
}

impl Biome {
    pub const ALL: [Biome; 5] = [Biome::Meadow, Biome::Forest, Biome::Hills, Biome::Marsh, Biome::Snow];

    /// What a chunk of `theme`'s leg grows, from the noise's `wild` pick.
    /// Snow belongs to snow peaks, so grassland never turns white.
    pub fn within(theme: Theme, wild: Biome) -> Biome {
        match theme {
            Theme::Grassland if wild == Biome::Snow => Biome::Hills,
            Theme::Grassland => wild,
            Theme::SnowPeak => Biome::Snow,
            Theme::SpiderCave | Theme::LavaCave | Theme::IceCave => Biome::Hills,
            Theme::River if matches!(wild, Biome::Snow | Biome::Hills) => Biome::Forest,
            Theme::River => wild,
            Theme::Valley if matches!(wild, Biome::Snow | Biome::Meadow) => Biome::Hills,
            Theme::Valley => wild,
        }
    }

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

/// What one leg of the road, from one town to the next, is like to cross.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Theme {
    /// Meadow and woods along the road; wolves and deer.
    Grassland,
    /// Over a snowy pass and down its slopes on skis; snow leopards.
    SnowPeak,
    /// A dark gorge strung with webs; giant spiders.
    SpiderCave,
    /// A red gorge over pools of lava; lava guardians.
    LavaCave,
    /// A blue gorge floored with ice; soldiers made of ice.
    IceCave,
    /// A wide river to swim across; crocodiles.
    River,
    /// Off a cliff top, over a deep valley, to a lower far rim, borne on
    /// flying robes; stags and dire wolves on the valley floor.
    Valley,
}

impl Theme {
    pub const ALL: [Theme; 7] = [
        Theme::Grassland,
        Theme::SnowPeak,
        Theme::SpiderCave,
        Theme::LavaCave,
        Theme::IceCave,
        Theme::River,
        Theme::Valley,
    ];

    /// The first leg either harsh cave may fall on.
    pub const HARSH_FROM: usize = 4;

    pub fn name(self) -> &'static str {
        match self {
            Theme::Grassland => "Grassland",
            Theme::SnowPeak => "Snow Peak",
            Theme::SpiderCave => "Spider Cave",
            Theme::LavaCave => "Lava Cave",
            Theme::IceCave => "Ice Cave",
            Theme::River => "River Crossing",
            Theme::Valley => "Cliff Valley",
        }
    }

    /// A gorge between rock walls under a dark sky.
    pub fn cave(self) -> bool {
        matches!(self, Theme::SpiderCave | Theme::LavaCave | Theme::IceCave)
    }

    fn harsh(self) -> bool {
        matches!(self, Theme::LavaCave | Theme::IceCave)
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
    House(Stage),
    /// One stretch of a town's wall: a log, or stone block.
    Post(Stage),
    /// A round tower on a town's wall; `size` is its drum.
    Tower,
    /// Across a town's opening until its guardian falls.
    Gate {
        town: u16,
    },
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
    /// A rock spire in a cave: a stalagmite, an ice spike, or cooled lava.
    Spire,
    /// A glowing crystal growing from a cave's floor, variant 0 to 2.
    Crystal(u8),
    /// A spider's web strung low across a cave's floor.
    Web,
    /// Reeds on a river's bank.
    Reed,
    /// Flying robes hung at a valley's cliff top: each hero who comes by
    /// takes one.
    RobeRack,
}

impl PropKind {
    /// Whether a hero can press Use on it.
    pub fn usable(self) -> bool {
        matches!(
            self,
            PropKind::Chest | PropKind::Ore(_) | PropKind::Log | PropKind::Shrine | PropKind::Stall | PropKind::Anvil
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
        Prop { kind, pos, yaw, size }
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
        let circle = |radius: f32| Some(Footprint::Circle { center: self.pos, radius });
        match self.kind {
            PropKind::Tree(_) | PropKind::Pine(_) => circle(0.45 * self.size.x),
            PropKind::Rock(_) => circle(0.9 * self.size.x),
            PropKind::House(_) => Some(Footprint::Aabb(Aabb2::centered(self.pos, Vec2::new(self.size.x / 2.0, self.size.z / 2.0)))),
            // A post faces out of town, so its wall runs across its yaw.
            PropKind::Post(_) => {
                let along = facing(self.yaw + std::f32::consts::FRAC_PI_2);
                self.wall(along)
            }
            // A plank's yaw runs along the gate.
            PropKind::Gate { .. } if !open => self.wall(facing(self.yaw)),
            PropKind::Pillar | PropKind::Shrine | PropKind::Waystone | PropKind::RobeRack => circle(0.6),
            PropKind::Tower => circle(0.5 * self.size.x),
            PropKind::Spire => circle(0.5 * self.size.x),
            PropKind::Crystal(_) => circle(0.35 * self.size.x),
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
        species: Species,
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

/// What ground is like underfoot.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Footing {
    Ground,
    /// A snow peak's slopes off the road: ski.
    Snow,
    /// An ice cave's floor: slide.
    Ice,
}

/// What a chunk's low ground is flooded with.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Pool {
    Water,
    Lava,
}

/// Where a river crosses a leg's road.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct River {
    pub center: Vec2,
    /// Along the river, across the road.
    pub flow: Vec2,
    /// Its surface's height.
    pub level: f32,
}

/// Where a valley leg's road runs off a cliff, over a valley, and on from
/// its lower far rim. The road runs straight across.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Valley {
    /// The middle of the valley floor, on the road.
    pub center: Vec2,
    /// Along the road toward the leg's town.
    pub ahead: Vec2,
    /// How far along the road the towns before and after lie, from the
    /// middle.
    pub from: f32,
    pub to: f32,
}

impl Valley {
    /// How far `p` is past the valley's middle along the road, and out
    /// from the road.
    pub fn place(&self, p: Vec2) -> (f32, f32) {
        let d = p - self.center;
        let along = d.dot(self.ahead);
        (along, (d - self.ahead * along).length())
    }

    /// The robe rack, on the cliff top at the road's right hand.
    pub fn rack(&self) -> Vec2 {
        let right = Vec2::new(-self.ahead.y, self.ahead.x);
        self.center - self.ahead * (VALLEY_RIM + 6.0) + right * (ROAD_WIDTH + 1.0)
    }

    /// Where the near and far rims' tops are along the road, from the
    /// middle.
    pub fn rims(&self) -> (f32, f32) {
        (-VALLEY_RIM, VALLEY_RIM)
    }

    /// How far up its rim's height the road has climbed at `along`, 0 by
    /// either town and 1 near the rims: evenly, so no stretch is steeper
    /// than the rest.
    fn climbed(&self, along: f32) -> f32 {
        let top = VALLEY_RIM + VALLEY_TOP;
        if along < 0.0 {
            let start = self.from + VALLEY_SETTLE;
            ((along - start) / (-top - start)).clamp(0.0, 1.0)
        } else {
            let start = self.to - VALLEY_SETTLE;
            ((start - along) / (start - top)).clamp(0.0, 1.0)
        }
    }
}

impl River {
    /// How far `p` is from the river's middle line, across it.
    pub fn across(&self, p: Vec2) -> f32 {
        let d = p - self.center;
        (d - self.flow * d.dot(self.flow)).length()
    }

    /// How far `p` is from the stretch of the river's middle line that runs.
    fn off_course(&self, p: Vec2) -> f32 {
        let half = self.flow * RIVER_REACH;
        segment_distance(p, self.center - half, self.center + half)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chunk {
    pub key: ChunkKey,
    pub theme: Theme,
    pub biome: Biome,
    pub props: Vec<Prop>,
    pub roads: Vec<Road>,
    pub sites: Vec<Site>,
    #[serde(skip)]
    pub spawns: Vec<Spawn>,
    /// Ground height in metres, `HEIGHT_SIDE` rows of `HEIGHT_SIDE`, row
    /// by row along z from the chunk's origin.
    pub heights: Vec<f32>,
    /// What fills the chunk's ground wherever it lies below this height.
    pub pool: Option<(Pool, f32)>,
}

impl Chunk {
    pub fn within_limits(&self) -> bool {
        self.props.len() <= MAX_PROPS
            && self.roads.len() <= 64
            && self.sites.len() <= 16
            && self.heights.len() == HEIGHT_SIDE * HEIGHT_SIDE
            && self.heights.iter().all(|h| (0.0..=MAX_HEIGHT).contains(h))
            && self.pool.is_none_or(|(_, l)| (0.0..=MAX_HEIGHT).contains(&l))
    }

    /// What `p` stands in, and its surface, if the ground there lies under
    /// the chunk's pool.
    pub fn pool_at(&self, p: Vec2) -> Option<(Pool, f32)> {
        self.pool.filter(|(_, level)| self.height(p) < *level)
    }

    /// The ground at sample `(x, z)`.
    pub fn sample(&self, x: usize, z: usize) -> f32 {
        self.heights[z * HEIGHT_SIDE + x]
    }

    /// The ground's height at `p`, bilinear between samples, with `p` held
    /// to this chunk's square.
    pub fn height(&self, p: Vec2) -> f32 {
        let last = (HEIGHT_SIDE - 1) as f32;
        let g = ((p - self.key.origin()) * (1.0 / HEIGHT_STEP)).clamp(Vec2::ZERO, Vec2::new(last, last));
        let (x, z) = (g.x.floor().min(last - 1.0), g.y.floor().min(last - 1.0));
        let (fx, fz) = (g.x - x, g.y - z);
        let (x, z) = (x as usize, z as usize);
        let top = self.sample(x, z) + (self.sample(x + 1, z) - self.sample(x, z)) * fx;
        let bot = self.sample(x, z + 1) + (self.sample(x + 1, z + 1) - self.sample(x, z + 1)) * fx;
        top + (bot - top) * fz
    }
}

/// The road from town to town.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    /// Town centres, town 0 at the origin.
    pub towns: Vec<Vec2>,
    /// The road as a polyline through every town, with bends between.
    pub path: Vec<Vec2>,
    /// What each leg is like: `legs[n]` is the road into town `n`, and
    /// `legs[0]` the land around the first town.
    pub legs: Vec<Theme>,
    /// What each leg asks: `errands[n]` is the errand of the road into
    /// town `n`; `errands[0]` leads nowhere.
    pub errands: Vec<crate::errand::Errand>,
    /// The river across each river leg's road, by leg.
    pub rivers: BTreeMap<usize, River>,
    /// The valley across each valley leg's road, by leg.
    pub valleys: BTreeMap<usize, Valley>,
    /// The way the road heads overall. Every town lies further along it
    /// than the one before, so lookups need only search the nearby legs.
    ahead: Vec2,
    /// How far along `ahead` each town lies, rising.
    marks: Vec<f32>,
    /// The longest piece of road: a piece's bounding box strays no further
    /// from it than this.
    longest: f32,
}

/// How far a bend in the road strays across `ahead` from its leg's towns.
const BEND_SLACK: f32 = 24.0;
/// Room for rounding, far down the road, in how far along `ahead` a
/// point lies.
const MARK_SLACK: f32 = 1.0;

/// The nearest piece of road to a point.
#[derive(Copy, Clone, Debug)]
pub struct Piece {
    /// Which leg it is on.
    pub leg: usize,
    /// How far along the leg, from 0 at its start to 1 at its town.
    pub along: f32,
    pub distance: f32,
}

impl Route {
    pub fn new(seed: u64) -> Route {
        let mut rng = Rng::new(mix(seed, 0x0005_eed0_f0ad, 0));
        let base = rng.range(0.0, std::f32::consts::TAU);
        let mut drift = 0.0f32;
        let mut towns = vec![Vec2::ZERO];
        let mut path = vec![Vec2::ZERO];
        let legs = legs(seed);
        for &leg in &legs[1..] {
            drift = (drift + rng.range(-0.7, 0.7)).clamp(-1.0, 1.0);
            let heading = base + drift;
            let from = *towns.last().expect("starts with town 0");
            let stretch = if leg == Theme::Valley { VALLEY_STRETCH } else { 1.0 };
            let to = from + facing(heading) * rng.range(230.0, 320.0) * stretch;
            let side = facing(heading + std::f32::consts::FRAC_PI_2);
            for t in [0.25, 0.5, 0.75] {
                let bend = rng.range(-22.0, 22.0);
                path.push(from.lerp(to, t) + side * bend);
            }
            if leg == Theme::Valley {
                // Straight over the valley, so a glide along the road keeps to it.
                let at = path.len() - 2;
                path[at] = path[at - 1].lerp(path[at + 1], 0.5);
            }
            path.push(to);
            towns.push(to);
        }
        let rivers = legs
            .iter()
            .enumerate()
            .filter(|(_, t)| **t == Theme::River)
            .map(|(n, _)| {
                let at = 4 * (n - 1);
                let road = (path[at + 3] - path[at + 1]).normalize_or_zero();
                let center = path[at + 2];
                let river = River {
                    center,
                    flow: Vec2::new(-road.y, road.x),
                    level: (base_height(seed, center) - 0.6).max(0.0),
                };
                (n, river)
            })
            .collect();
        let valleys = legs
            .iter()
            .enumerate()
            .filter(|(_, t)| **t == Theme::Valley)
            .map(|(n, _)| {
                let at = 4 * (n - 1);
                let (center, ahead) = (path[at + 2], (path[at + 3] - path[at + 1]).normalize_or_zero());
                let valley = Valley {
                    center,
                    ahead,
                    from: (towns[n - 1] - center).dot(ahead),
                    to: (towns[n] - center).dot(ahead),
                };
                (n, valley)
            })
            .collect();
        let errands = legs.iter().enumerate().map(|(n, t)| crate::errand::Errand::of(seed, n, *t)).collect();
        let ahead = facing(base);
        let marks = towns.iter().map(|t| t.dot(ahead)).collect();
        let longest = path.windows(2).map(|w| w[0].distance(w[1])).fold(0.0, f32::max);
        Route {
            towns,
            path,
            legs,
            errands,
            rivers,
            valleys,
            ahead,
            marks,
            longest,
        }
    }

    /// The legs any of whose road lies between `lo` and `hi` along `ahead`.
    fn legs_between(&self, lo: f32, hi: f32) -> std::ops::RangeInclusive<usize> {
        // Leg j runs from town j - 1 to town j, its bends within BEND_SLACK.
        let first = self.marks.partition_point(|&m| m + BEND_SLACK < lo).max(1);
        let last = self.marks.partition_point(|&m| m - BEND_SLACK <= hi).min(self.towns.len() - 1);
        first..=last
    }

    /// The piece of road nearest `p`.
    pub fn piece(&self, p: Vec2) -> Piece {
        let s = p.dot(self.ahead);
        let mut near = self.legs_between(s, s);
        if near.is_empty() {
            // Before the first town or past the last: the end leg is nearest.
            let end = if s < self.marks[0] { 1 } else { self.towns.len() - 1 };
            near = end..=end;
        }
        let guess = self.piece_among(p, near).distance + MARK_SLACK;
        self.piece_among(p, self.legs_between(s - guess, s + guess))
    }

    /// The piece of road nearest `p` on the legs `legs`.
    fn piece_among(&self, p: Vec2, legs: std::ops::RangeInclusive<usize>) -> Piece {
        // The path holds four points per leg, so piece i is on leg i / 4 + 1.
        let mut best = Piece {
            leg: 0,
            along: 0.0,
            distance: f32::INFINITY,
        };
        let (first, last) = legs.into_inner();
        if first > last {
            return best;
        }
        let start = 4 * (first - 1);
        for (i, w) in self.path[start..=4 * last].windows(2).enumerate() {
            let i = start + i;
            let (a, b) = (w[0], w[1]);
            let ab = b - a;
            let len2 = ab.dot(ab);
            let t = if len2 > 0.0 { ((p - a).dot(ab) / len2).clamp(0.0, 1.0) } else { 0.0 };
            let distance = p.distance(a + ab * t);
            if distance < best.distance {
                best = Piece {
                    leg: i / 4 + 1,
                    along: ((i % 4) as f32 + t) / 4.0,
                    distance,
                };
            }
        }
        best
    }

    /// The river whose banks hold `p`, if any.
    pub fn river_near(&self, p: Vec2, pad: f32) -> Option<&River> {
        let reach = RIVER_REACH + RIVER_HALF + RIVER_BANK + pad;
        let s = p.dot(self.ahead);
        let legs = self.legs_between(s - reach, s + reach);
        if legs.is_empty() {
            return None;
        }
        self.rivers.range(legs).map(|(_, r)| r).find(|r| r.off_course(p) <= RIVER_HALF + RIVER_BANK + pad)
    }

    /// The leg `p` lies on: town `n`'s safe circle keeps the theme of the
    /// road into it, and elsewhere the nearest piece of road decides.
    pub fn theme_at(&self, p: Vec2) -> Theme {
        let (n, d) = self.nearest_town(p);
        let leg = if d <= TOWN_RADIUS { n } else { self.piece(p).leg };
        self.legs.get(leg).copied().unwrap_or(Theme::Grassland)
    }

    /// The pieces of road that pass within `pad` of `b`.
    pub fn roads_near(&self, b: Aabb2, pad: f32) -> Vec<Road> {
        let b = b.grow(pad);
        // A piece counts when its bounding box meets `b`, and that box may
        // reach `longest` past the piece itself.
        let corners = [b.min, b.max, Vec2::new(b.min.x, b.max.y), Vec2::new(b.max.x, b.min.y)].map(|c| c.dot(self.ahead));
        let lo = corners.iter().copied().fold(f32::INFINITY, f32::min) - self.longest;
        let hi = corners.iter().copied().fold(f32::NEG_INFINITY, f32::max) + self.longest;
        let (first, last) = self.legs_between(lo, hi).into_inner();
        if first > last {
            return Vec::new();
        }
        self.path[4 * (first - 1)..=4 * last]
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
        let at = self.marks.partition_point(|&m| m < p.dot(self.ahead));
        let guess = [at.saturating_sub(1), at.min(self.towns.len() - 1)]
            .map(|n| self.towns[n].distance(p))
            .into_iter()
            .fold(f32::INFINITY, f32::min);
        self.towns_near(p, guess)
            .map(|i| (i, self.towns[i].distance(p)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or((0, p.length()))
    }

    /// Towns that might lie within `reach` of `p`, and none that cannot.
    pub fn towns_near(&self, p: Vec2, reach: f32) -> std::ops::Range<usize> {
        let (s, reach) = (p.dot(self.ahead), reach + MARK_SLACK);
        self.marks.partition_point(|&m| m < s - reach)..self.marks.partition_point(|&m| m <= s + reach)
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
        let dir = |i: Option<usize>| i.and_then(|i| self.path.get(i)).map(|&p| (p - c).normalize_or_zero());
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

    /// The spot `off` metres to the right of the road, walking toward town
    /// `leg`, `along` the way through that leg; and which way is away from
    /// the road there.
    pub fn beside(&self, leg: usize, along: f32, off: f32) -> Option<(Vec2, Vec2)> {
        let first = 4 * leg.checked_sub(1)?;
        let f = along.clamp(0.0, 1.0) * 4.0;
        let i = (f.floor() as usize).min(3);
        let (a, b) = (*self.path.get(first + i)?, *self.path.get(first + i + 1)?);
        let on = a.lerp(b, f - i as f32);
        let right = crate::geom::right(yaw_of(b - a));
        let away = if off < 0.0 { -right } else { right };
        Some((on + right * off, away))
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

/// The level of town `n`'s helpers before their jitter.
pub fn town_level(n: usize) -> u8 {
    (1 + 2 * n).min(usize::from(crate::stats::MAX_LEVEL)) as u8
}

/// Each leg's theme: the start and the first leg are grassland, no theme
/// comes twice running, and the harsh caves wait for `Theme::HARSH_FROM`.
fn legs(seed: u64) -> Vec<Theme> {
    let mut rng = Rng::new(mix(seed, 0x7e_3e5, 0));
    let mut legs = vec![Theme::Grassland, Theme::Grassland];
    for n in 2..MAX_TOWNS {
        let prev = legs[n - 1];
        let open: Vec<Theme> = Theme::ALL
            .into_iter()
            .filter(|t| *t != prev && (n >= Theme::HARSH_FROM || !t.harsh()))
            .collect();
        legs.push(open[rng.below(open.len())]);
    }
    legs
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
        self.chunks.entry(key).or_insert_with(|| generate(seed, key, route))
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

    /// The ground's height at `p`, if its chunk is built.
    pub fn height(&self, p: Vec2) -> Option<f32> {
        Some(self.chunks.get(&ChunkKey::of(p))?.height(p))
    }

    /// What `p` stands in, and its surface, if its chunk is built.
    pub fn pool_at(&self, p: Vec2) -> Option<(Pool, f32)> {
        self.chunks.get(&ChunkKey::of(p))?.pool_at(p)
    }

    /// What `p` is like to stand on.
    pub fn footing(&self, p: Vec2) -> Footing {
        let Some(c) = self.chunks.get(&ChunkKey::of(p)) else {
            return Footing::Ground;
        };
        match c.theme {
            Theme::IceCave => Footing::Ice,
            Theme::SnowPeak if self.route.town_at(p).is_none() && c.roads.iter().all(|r| r.distance(p) > ROAD_WIDTH / 2.0 + 0.5) => Footing::Snow,
            _ => Footing::Ground,
        }
    }

    /// The leg `p`'s chunk lies on, if it is built.
    pub fn theme(&self, p: Vec2) -> Option<Theme> {
        Some(self.chunks.get(&ChunkKey::of(p))?.theme)
    }

    /// The prop at `index` in `key`'s chunk.
    pub fn prop(&self, key: ChunkKey, index: u16) -> Option<&Prop> {
        self.chunks.get(&key)?.props.get(usize::from(index))
    }
}

/// SplitMix64 over the seed, two coordinates, and a salt.
pub(crate) fn mix(seed: u64, a: i64, b: i64) -> u64 {
    let mut z = seed ^ (a as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (b as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f);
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

/// Groves and clearings, in metres across.
const GROVE: f32 = 48.0;

/// How many times the mean chance of a tree there is at `p`: over 1 in a
/// grove, under 1 in a clearing, and 1 on average, so groves gather a
/// biome's trees without changing how many it has. `cluster` 0 is
/// everywhere 1; at 1 a clearing is bare.
fn grove(seed: u64, p: Vec2, cluster: f32) -> f32 {
    // Symmetric about the noise's middle, so its mean stays one half.
    let s = smoothstep(0.35, 0.65, noise(seed, p, GROVE, 40));
    1.0 + cluster * (2.0 * s - 1.0)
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

fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Past the flat ground around roads, towns, and lairs, the land rises to
/// its full relief over this many metres.
const FLAT_FADE: f32 = 16.0;

/// The land's broad swell, before any relief.
fn base_height(seed: u64, p: Vec2) -> f32 {
    2.0 + 8.0 * noise(seed, p, 420.0, 20)
}

/// Where lava runs in a lava cave: channels beside the road, below its floor.
fn lava_channel(seed: u64, p: Vec2, road: f32) -> f32 {
    let shoulder = smoothstep(6.0, 7.5, road) * (1.0 - smoothstep(11.0, 12.5, road));
    shoulder * smoothstep(0.5, 0.6, noise(seed, p, 18.0, 31))
}

/// The surface of the lava in a lava cave's chunk around `center`: below
/// every floor the chunk holds, above every channel.
fn lava_level(seed: u64, center: Vec2) -> f32 {
    (base_height(seed, center) - 0.9).max(0.0)
}

/// The ground's height at `p`. Called only while generating: replicas read
/// heights from the chunks the room sends.
pub fn height_at(seed: u64, route: &Route, p: Vec2) -> f32 {
    // The same fields `biome_at` thresholds, read smoothly so relief has no
    // step where one biome meets the next.
    let wet = noise(seed, p, 180.0, 1);
    let cold = noise(seed, p, 260.0, 2) + p.length() / 6000.0;
    let hills = smoothstep(0.6, 0.72, cold) * (1.0 - smoothstep(0.44, 0.52, wet));
    let rugged = hills.max(smoothstep(0.88, 0.97, cold));
    let marsh = smoothstep(0.66, 0.76, wet) * (1.0 - rugged);

    let base = base_height(seed, p);
    let rolling = 0.65 * noise(seed, p, 90.0, 21) + 0.35 * noise(seed, p, 34.0, 22);
    let relief = (5.0 + 9.0 * rugged) * (1.0 - 0.9 * marsh);
    // Terraces: whole steps of 6 to 15 m, each climbing in the last tenth of
    // its run, so the slope between them is a cliff.
    let t = 3.0 * noise(seed, p, 140.0, 23);
    let step = 6.0 + 9.0 * noise(seed, p, 300.0, 24);
    let terrace = (t.floor() + smoothstep(0.9, 1.0, t.fract())) * step * rugged;
    let mut detail = rolling * relief + terrace;

    let piece = route.piece(p);
    let road = piece.distance;
    let (n, town) = route.nearest_town(p);
    let lair = route.lair(n).map_or(f32::INFINITY, |l| l.distance(p));
    let theme = if town <= TOWN_RADIUS { route.legs.get(n) } else { route.legs.get(piece.leg) }
        .copied()
        .unwrap_or(Theme::Grassland);

    let pad = ROAD_WIDTH + 6.0;
    let open = smoothstep(0.0, FLAT_FADE, road - pad)
        .min(smoothstep(0.0, FLAT_FADE, town - TOWN_RADIUS - 6.0))
        .min(smoothstep(0.0, FLAT_FADE, lair - 18.0));
    let mut ground = base;
    let mut walls = 0.0;
    match theme {
        Theme::SnowPeak => {
            // The road climbs to a pass halfway, and mountainsides fall to
            // it from either hand: the slopes to ski.
            let a = piece.along;
            ground += 11.0 * smoothstep(0.08, 0.5, a) * (1.0 - smoothstep(0.5, 0.92, a));
            detail += (12.0 + 10.0 * noise(seed, p, 70.0, 32)) * smoothstep(0.0, 50.0, road - pad);
        }
        Theme::SpiderCave | Theme::LavaCave | Theme::IceCave => {
            // A gorge: sheer walls a stride past the road's shoulders,
            // standing back where a guardian waits and around a town.
            let wide = 8.0 * (1.0 - smoothstep(10.0, 30.0, lair));
            let from = CAVE_FLOOR + wide;
            walls = (20.0 + 12.0 * noise(seed, p, 26.0, 33)) * smoothstep(from, from + 5.0, road) * smoothstep(TOWN_RADIUS + 6.0, TOWN_RADIUS + 20.0, town);
            detail = detail.min(1.5);
            if theme == Theme::LavaCave {
                ground -= 2.2 * lava_channel(seed, p, road) * smoothstep(TOWN_RADIUS + 4.0, TOWN_RADIUS + 10.0, town);
            }
        }
        Theme::Valley => {
            // The road climbs to the cliff top and comes down from the far
            // rim; the land closes the valley off away from the road and
            // around each town.
            if let Some(v) = route.valleys.get(&piece.leg) {
                let (along, _) = v.place(p);
                let rim = if along < 0.0 { VALLEY_NEAR } else { VALLEY_FAR };
                ground += (rim - ground).max(0.0) * v.climbed(along) * valley_spread(v, p);
            }
        }
        Theme::Grassland | Theme::River => {}
    }
    let mut h = ground + detail * open + walls;
    // After the road's flattening, or the road would fill the valley.
    if theme == Theme::Valley
        && let Some(v) = route.valleys.get(&piece.leg)
    {
        let (along, _) = v.place(p);
        // Straight down from a sharp lip: a rounded one would walk a hero
        // down the first metres of the drop.
        let cut = ((VALLEY_RIM - along.abs()) / (VALLEY_RIM - VALLEY_FOOT)).clamp(0.0, 1.0) * valley_spread(v, p);
        let floor = VALLEY_FLOOR + 2.5 * rolling;
        h += (floor - h) * cut;
    }
    if let Some(r) = route.river_near(p, 100.0) {
        // Dry ground well above the surface beside the river, so only its
        // bed floods; then the bed, shelving to its ends.
        let dry = r.level + 0.3;
        h += (dry - h).max(0.0) * (1.0 - smoothstep(RIVER_HALF + 60.0, RIVER_HALF + 100.0, r.off_course(p)));
        let d = p - r.center;
        let bed =
            (1.0 - smoothstep(RIVER_HALF, RIVER_HALF + RIVER_BANK, r.across(p))) * (1.0 - smoothstep(RIVER_REACH - 30.0, RIVER_REACH, d.dot(r.flow).abs()));
        h += (r.level - RIVER_DEPTH - h) * bed;
    }
    h.clamp(0.0, MAX_HEIGHT)
}

/// 1 by the road across a valley, falling to 0 where the land closes it.
fn valley_spread(v: &Valley, p: Vec2) -> f32 {
    1.0 - smoothstep(VALLEY_REACH, VALLEY_REACH + 50.0, v.place(p).1)
}

fn segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let len2 = ab.dot(ab);
    let t = if len2 > 0.0 { ((p - a).dot(ab) / len2).clamp(0.0, 1.0) } else { 0.0 };
    p.distance(a + ab * t)
}

/// Town `n`'s walls, houses, stall, anvil, and waystone, in world space.
pub fn town_props(seed: u64, route: &Route, n: usize) -> Vec<Prop> {
    let Some(&c) = route.towns.get(n) else {
        return Vec::new();
    };
    let mut rng = Rng::new(mix(seed, 0x70_77, n as i64));
    let stage = Stage::of(n);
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
        let tall = match stage {
            Stage::Hamlet => 2.6,
            Stage::Village => 3.1,
            Stage::Town => 3.8,
            Stage::City => 4.6,
        };
        // Logs differ; dressed stone runs level.
        let h = tall + if stage.stone() { 0.0 } else { rng.range(-0.3, 0.3) };
        // `size.z` is the stretch of wall this post holds: as far as the
        // next post, so neighbours' solids overlap into one smooth wall.
        let spacing = std::f32::consts::TAU * TOWN_RADIUS / posts as f32;
        props.push(Prop::new(
            PropKind::Post(stage),
            c + dir * TOWN_RADIUS,
            a,
            Vec3::new(if stage.stone() { 0.9 } else { 0.5 }, h, spacing + 0.1),
        ));
    }
    // Towers stand evenly round a stone wall, clear of its openings.
    let towers = match stage {
        Stage::Hamlet | Stage::Village => 0,
        Stage::Town => 4,
        Stage::City => 6,
    };
    let turn = rng.range(0.0, std::f32::consts::TAU);
    for i in 0..towers {
        let dir = facing(turn + i as f32 / towers as f32 * std::f32::consts::TAU);
        if openings.iter().any(|o| angle_between(*o, dir) < gap + 0.2) {
            continue;
        }
        let (w, h) = if stage == Stage::City { (3.4, 8.5) } else { (2.8, 6.5) };
        props.push(Prop::new(PropKind::Tower, c + dir * TOWN_RADIUS, 0.0, Vec3::new(w, h, w)));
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
    props.push(Prop::new(PropKind::Waystone, c + Vec2::new(0.0, 0.0), 0.0, Vec3::new(1.0, 2.2, 1.0)));
    // Stall and anvil sit beside the square, off the road.
    let side = out.or(into).map_or(Vec2::new(1.0, 0.0), |d| Vec2::new(-d.y, d.x));
    props.push(Prop::new(PropKind::Stall, c + side * 6.0, yaw_of(-side), Vec3::new(2.4, 2.2, 1.6)));
    props.push(Prop::new(PropKind::Anvil, c - side * 6.0, yaw_of(side), Vec3::new(1.0, 0.9, 0.6)));
    let houses = match stage {
        Stage::Hamlet => 4 + rng.below(3),
        Stage::Village => 6 + rng.below(2),
        Stage::Town => 8 + rng.below(2),
        Stage::City => 9 + rng.below(2),
    };
    // Wider and taller as the town grows; a town's houses have two storeys,
    // a city's two or three.
    let (wide, high) = match stage {
        Stage::Hamlet => ([5.0, 7.5], [3.0, 4.2]),
        Stage::Village => ([5.5, 8.0], [3.4, 4.8]),
        Stage::Town => ([5.5, 7.5], [5.6, 6.6]),
        Stage::City => ([5.5, 7.0], [6.0, 9.0]),
    };
    // Crowded rings sit closer to even, and none crowds the one before.
    let sway = if houses > 7 { 0.2 } else { 0.4 };
    let mut built: Vec<Aabb2> = Vec::new();
    for i in 0..houses {
        let mut a = (i as f32 + 0.5 + rng.range(-sway, sway)) / houses as f32 * std::f32::consts::TAU;
        // One in a road's way steps aside to the road's edge.
        for o in &openings {
            let off = wrap_angle(a - yaw_of(*o));
            if off.abs() < ROAD_CLEAR {
                a = yaw_of(*o) + ROAD_CLEAR.copysign(off);
            }
        }
        let dir = facing(a);
        if openings.iter().any(|o| angle_between(*o, dir) < ROAD_CLEAR - 0.01) {
            continue;
        }
        let (w, d) = (rng.range(wide[0], wide[1]), rng.range(4.5, 6.5));
        let (w, d) = if dir.x.abs() > dir.y.abs() { (d, w) } else { (w, d) };
        let room = Aabb2::centered(c + dir * 14.0, Vec2::new(w / 2.0 + 0.5, d / 2.0 + 0.5));
        if built.iter().any(|b| b.overlaps(&room)) {
            continue;
        }
        built.push(room);
        props.push(Prop::new(
            PropKind::House(stage),
            c + dir * 14.0,
            0.0,
            Vec3::new(w, rng.range(high[0], high[1]), d),
        ));
    }
    props
}

/// How far round a town's ring, in radians, its houses keep from a road.
const ROAD_CLEAR: f32 = 0.55;

/// `a` brought into -π..π.
fn wrap_angle(a: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (a + PI).rem_euclid(TAU) - PI
}

fn angle_between(a: Vec2, b: Vec2) -> f32 {
    a.normalize_or_zero().dot(b.normalize_or_zero()).clamp(-1.0, 1.0).acos()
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
    let theme = route.theme_at(center);
    let biome = Biome::within(theme, biome_at(seed, center));
    let roads = route.roads_near(bounds, ROAD_WIDTH);
    let mut props = Vec::new();
    let mut sites = Vec::new();
    let mut spawns = Vec::new();
    let (near_town, town_dist) = route.nearest_town(center);

    let mut heights = Vec::with_capacity(HEIGHT_SIDE * HEIGHT_SIDE);
    for z in 0..HEIGHT_SIDE {
        for x in 0..HEIGHT_SIDE {
            let at = key.origin() + Vec2::new(x as f32, z as f32) * HEIGHT_STEP;
            heights.push(height_at(seed, route, at));
        }
    }
    // A chunk within reach of a river's bed holds its water; every lava
    // cave's chunk holds lava in its channels.
    let river = route.river_near(center, CHUNK * 0.75);
    let pool = match (river, theme) {
        (Some(r), _) => Some((Pool::Water, r.level)),
        (None, Theme::LavaCave) => Some((Pool::Lava, lava_level(seed, center))),
        _ => None,
    };
    let land = Chunk {
        key,
        theme,
        biome,
        props: Vec::new(),
        roads: Vec::new(),
        sites: Vec::new(),
        spawns: Vec::new(),
        heights: heights.clone(),
        pool,
    };
    let dry = |p: Vec2| land.pool_at(p).is_none();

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
                    level: town_level(n).saturating_sub(trng.below(2) as u8).max(1),
                    at: t + facing(a) * trng.range(4.0, 9.0),
                    name: ((n as u16).wrapping_mul(7).wrapping_add(i * 3)) % NAMES,
                    female: trng.chance(0.5),
                });
            }
        }
        if let Some(lair) = route.lair(n)
            && ChunkKey::of(lair) == key
        {
            let theme = route.legs.get(n).copied().unwrap_or(Theme::Grassland);
            spawns.push(Spawn::Guardian {
                species: Species::guardian_of(theme).0,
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
                props.push(Prop::new(PropKind::Bones, lair + facing(a) * (4.0 + i as f32), a, Vec3::new(1.0, 1.0, 1.0)));
            }
        }
    }

    for v in route.valleys.values() {
        if ChunkKey::of(v.rack()) == key {
            props.push(Prop::new(PropKind::RobeRack, v.rack(), yaw_of(-v.ahead), Vec3::new(1.0, 1.0, 1.0)));
        }
    }

    let road_dist = |p: Vec2| roads.iter().map(|r| r.distance(p)).fold(f32::INFINITY, f32::min);
    let town_clear = |p: Vec2| {
        route
            .towns_near(p, LAIR_OUT + 12.0 + TOWN_RADIUS + 5.0)
            .all(|n| route.towns[n].distance(p) > TOWN_RADIUS + 5.0 && route.lair(n).is_none_or(|l| l.distance(p) > 12.0))
    };

    // A side goal, now and then, away from road and town.
    // Set pieces: each pinned one whose props reach this chunk, and now and
    // then a scattered side goal away from road and town.
    let content = content::get();
    let mut cleared: Vec<(Vec2, f32)> = Vec::new();
    let mut set_down = |piece: &SetPiece, anchor: Vec2, yaw: f32, rng: &mut Rng, cleared: &mut Vec<(Vec2, f32)>| {
        let laid = lay(piece, anchor, yaw, rng, route.level_at(anchor), (theme, biome), &content.sites);
        props.extend(laid.props.into_iter().filter(|p| ChunkKey::of(p.pos) == key));
        if ChunkKey::of(anchor) == key {
            spawns.extend(laid.spawns);
            sites.extend(piece.site.map(|kind| Site { kind, pos: anchor }));
        }
        cleared.push((anchor, piece.clear));
    };
    for piece in &content.pieces {
        if let Place::Pinned { leg, along, off } = piece.place
            && let Some((anchor, away)) = route.beside(leg, along, off)
            && anchor.distance(center) < CHUNK + piece.reach()
        {
            let mut prng = Rng::new(mix(seed, PINNED_SALT, piece.name.bytes().fold(0, |h, b| h * 31 + i64::from(b))));
            set_down(piece, anchor, yaw_of(away), &mut prng, &mut cleared);
        }
    }
    if town_dist > content.sites.min_town && rng.chance(content.sites.chance) {
        let p = center + Vec2::new(rng.range(-6.0, 6.0), rng.range(-6.0, 6.0));
        let pinned_clear = cleared.iter().all(|(q, r)| q.distance(p) > r + content::SCATTER_REACH);
        if road_dist(p) > content.sites.min_road && town_clear(p) && dry(p) && pinned_clear {
            let piece = content.scattered(rng.below(content.scatter_weight()));
            let mut prng = Rng::new(mix(seed ^ SCATTER_SALT, i64::from(key.x), i64::from(key.z)));
            set_down(piece, p, 0.0, &mut prng, &mut cleared);
        }
    }

    // Scenery on a jittered grid: trees, bushes, and rocks in the open;
    // spires, crystals, and webs on a cave's floor.
    let content::Growth { trees, bushes, rocks, cluster } = content.scenery.growth(theme, biome);
    let content::Floor { spires, crystals, webs } = content.scenery.floor(theme);
    let cell = 4.0;
    let cells = (CHUNK / cell) as i32;
    for gz in 0..cells {
        for gx in 0..cells {
            let p = key.origin() + Vec2::new((gx as f32 + rng.range(0.15, 0.85)) * cell, (gz as f32 + rng.range(0.15, 0.85)) * cell);
            let roll = rng.unit();
            let yaw = rng.range(0.0, std::f32::consts::TAU);
            let s = rng.range(0.75, 1.25);
            if road_dist(p) < ROAD_WIDTH + 2.5 || !town_clear(p) || cleared.iter().any(|(q, r)| q.distance(p) < *r) || !dry(p) {
                continue;
            }
            if let Some(r) = river
                && r.across(p) < RIVER_HALF + RIVER_BANK + 3.0
            {
                if rng.chance(0.55) {
                    props.push(Prop::new(PropKind::Reed, p, yaw, Vec3::new(s, s, s)));
                }
                continue;
            }
            let floor = road_dist(p) < CAVE_FLOOR + 3.0;
            let trees = trees * grove(seed, p, cluster);
            let kind = if theme.cave() && floor && roll < spires + crystals + webs {
                if roll < spires {
                    PropKind::Spire
                } else if roll < spires + crystals {
                    PropKind::Crystal(rng.below(3) as u8)
                } else {
                    PropKind::Web
                }
            } else if roll < trees {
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

    // A pack of beasts roams most chunks outside town: in a cave, on its
    // floor by the road; by a river, in the water.
    if town_dist > TOWN_RADIUS + 25.0 && near_town < MAX_TOWNS && rng.chance(content.packs.chance) {
        let jitter = Vec2::new(rng.range(-10.0, 10.0), rng.range(-10.0, 10.0));
        let roll = rng.below(content::PACK_ROLLS);
        let extra = rng.below(3);
        let at = if theme.cave() {
            roads
                .iter()
                .map(|r| {
                    let ab = r.b - r.a;
                    let t = ((center - r.a).dot(ab) / ab.dot(ab).max(1e-6)).clamp(0.0, 1.0);
                    r.a + ab * t
                })
                .min_by(|a, b| a.distance(center).total_cmp(&b.distance(center)))
                .filter(|p| p.distance(center) < CHUNK)
                .map(|p| p + jitter * 0.3)
        } else if let Some(r) = river {
            let along = (center - r.center).dot(r.flow);
            Some(r.center + r.flow * along).filter(|p| land.pool_at(*p).is_some())
        } else {
            Some(center + jitter).filter(|p| dry(*p))
        };
        if let Some(p) = at.filter(|p| town_clear(*p)) {
            let (species, count) = content.packs.pick(theme, biome, river.is_some(), roll, extra);
            spawns.push(Spawn::Pack {
                species,
                count: count as u8,
                level: route.level_at(p),
                at: p,
            });
        }
    }

    Chunk {
        key,
        theme,
        biome,
        props,
        roads,
        sites,
        spawns,
        heights,
        pool,
    }
}

const PINNED_SALT: i64 = 0x0091_ece5;
const SCATTER_SALT: u64 = 0x5ca7_7e12;

/// What a piece puts down, wherever it falls.
struct Laid {
    props: Vec<Prop>,
    spawns: Vec<Spawn>,
}

/// Who keeps a camp on `theme`'s leg in `biome`: its leader, then the rest.
/// By a river, the grassland's, since crocodiles keep to the water.
fn camp(theme: Theme, biome: Biome) -> (Species, Species) {
    match theme {
        Theme::Grassland | Theme::River | Theme::Valley if matches!(biome, Biome::Hills) => (Species::DireWolf, Species::Stag),
        Theme::Grassland | Theme::River | Theme::Valley => (Species::DireWolf, Species::Wolf),
        t => (Species::guardian_of(t).1, Species::guardian_of(t).1),
    }
}

/// Every prop and spawn of `piece` set down at `anchor` and turned by `yaw`,
/// drawing from `rng` in the same order whichever chunk is being built.
fn lay(piece: &SetPiece, anchor: Vec2, yaw: f32, rng: &mut Rng, level: u8, (theme, biome): (Theme, Biome), sites: &content::Sites) -> Laid {
    let ahead = facing(yaw);
    let side = Vec2::new(ahead.y, -ahead.x);
    let place = |(x, z): (f32, f32)| anchor + side * x + ahead * z;
    let props = piece
        .props
        .iter()
        .map(|p| {
            let kind = match p.make {
                Make::Prop(kind) => kind,
                Make::VeinOre => {
                    let ores = sites.ores(level);
                    PropKind::Ore(ores[rng.below(ores.len())])
                }
            };
            let (x, y, z) = p.size;
            let y = p.tall.map_or(y, |(lo, hi)| rng.range(lo, hi));
            Prop::new(kind, place(p.at), p.yaw + yaw, Vec3::new(x, y, z))
        })
        .collect();
    let (leader, follower) = camp(theme, biome);
    let spawns = piece
        .spawns
        .iter()
        .map(|s| {
            let at = place(s.at);
            let level = level.saturating_add(s.level);
            let pack = |species| Spawn::Pack {
                species,
                count: s.count,
                level,
                at,
            };
            match s.who {
                Who::Beast(species) => pack(species),
                Who::CampLeader => pack(leader),
                Who::CampFollower => pack(follower),
                Who::Wanderer => Spawn::Hero {
                    class: Class::ALL[rng.below(Class::ALL.len())],
                    level: level.max(1),
                    at,
                    name: rng.below(usize::from(NAMES)) as u16,
                    female: rng.chance(0.5),
                },
            }
        })
        .collect();
    Laid { props, spawns }
}

/// Recruitable heroes' names, indexed by `Spawn::Hero::name`.
pub fn hero_name(i: u16) -> &'static str {
    const N: [&str; 64] = [
        "Lin", "Mei", "Bai", "Chen", "Yun", "Feng", "Hua", "Jin", "Lan", "Lei", "Ming", "Ning", "Qing", "Rui", "Shan", "Tao", "Wei", "Xia", "Yan", "Zhi", "An",
        "Bo", "Cai", "Dan", "En", "Fang", "Gang", "Hao", "Jun", "Kai", "Li", "Mo", "Nan", "Ou", "Ping", "Qiu", "Ren", "Song", "Tian", "Wu", "Xin", "Yu",
        "Zhao", "Ash", "Brin", "Cole", "Dara", "Eli", "Fenn", "Gale", "Hale", "Ivo", "Juno", "Kit", "Lark", "Mira", "Nell", "Orin", "Pax", "Quin", "Rhea",
        "Sage", "Tamsin", "Vale",
    ];
    N[usize::from(i) % N.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groves_gather_trees_without_changing_how_many_grow() {
        for seed in [1, 2, 3] {
            for cluster in [0.0, 0.6, 1.0] {
                let n = 200;
                let mean = (0..n * n)
                    .map(|i| grove(seed, Vec2::new((i % n) as f32 * 7.3, (i / n) as f32 * 7.3), cluster))
                    .sum::<f32>()
                    / (n * n) as f32;
                assert!((mean - 1.0).abs() < 0.15, "seed {seed}, cluster {cluster}: mean {mean}");
            }
        }
        // In the forest some chunks are groves and some are clearings.
        let route = Route::new(1);
        let forest: Vec<usize> = ChunkKey::new(0, -6)
            .around(9)
            .into_iter()
            .map(|k| generate(1, k, &route))
            .filter(|c| c.biome == Biome::Forest && c.roads.is_empty())
            .map(|c| c.props.iter().filter(|p| matches!(p.kind, PropKind::Tree(_) | PropKind::Pine(_))).count())
            .collect();
        let mean = forest.iter().sum::<usize>() as f32 / forest.len() as f32;
        let groves = forest.iter().filter(|&&n| n as f32 > mean * 1.4).count();
        let clearings = forest.iter().filter(|&&n| (n as f32) < mean * 0.6).count();
        assert!(
            groves >= 5 && clearings >= 5,
            "{groves} groves, {clearings} clearings of {}: {forest:?}",
            forest.len()
        );
    }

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
    fn each_town_is_built_grander_than_the_one_before() {
        let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
        for seed in [3, 7, 11] {
            let r = Route::new(seed);
            let mut last: Option<(Stage, f32, f32)> = None;
            for n in 0..MAX_TOWNS {
                let props = town_props(seed, &r, n);
                let heights = |k: fn(PropKind) -> bool| -> Vec<f32> { props.iter().filter(|p| k(p.kind)).map(|p| p.size.y).collect() };
                let walls = mean(&heights(|k| matches!(k, PropKind::Post(_))));
                let houses = mean(&heights(|k| matches!(k, PropKind::House(_))));
                let stage = Stage::of(n);
                if let Some((was, w, h)) = last {
                    assert!(stage >= was, "town {n} is not behind the one before");
                    if stage > was {
                        assert!(walls > w && houses > h, "town {n} is grander: walls {walls} > {w}, houses {houses} > {h}");
                    }
                }
                last = Some((stage, walls, houses));
                let towers = props.iter().filter(|p| p.kind == PropKind::Tower).count();
                assert_eq!(towers > 0, stage.stone(), "town {n}: stone walls have towers");
                let boxes: Vec<Aabb2> = props
                    .iter()
                    .filter_map(|p| match (p.kind, p.solid(false)) {
                        (PropKind::House(_), Some(Footprint::Aabb(b))) => Some(b),
                        _ => None,
                    })
                    .collect();
                assert!(boxes.len() >= 3, "town {n} has houses");
                for (i, a) in boxes.iter().enumerate() {
                    assert!(boxes[i + 1..].iter().all(|b| !a.overlaps(b)), "town {n}: houses overlap");
                }
            }
        }
    }

    #[test]
    fn the_road_joins_every_town_and_towns_are_spaced_out() {
        let r = Route::new(7);
        assert_eq!(r.towns.len(), MAX_TOWNS);
        assert_eq!(r.path.len(), 1 + 4 * (MAX_TOWNS - 1));
        for (n, t) in r.towns.iter().enumerate() {
            assert_eq!(r.path[4 * n], *t);
        }
        for (n, w) in r.towns.windows(2).enumerate() {
            let d = w[0].distance(w[1]);
            let stretch = if r.legs[n + 1] == Theme::Valley { VALLEY_STRETCH } else { 1.0 };
            assert!((230.0 * stretch..=320.0 * stretch).contains(&d), "{d}");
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
                    if matches!(prop.kind, PropKind::Tree(_) | PropKind::Pine(_) | PropKind::Rock(_)) {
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

    fn rise(c: &Chunk, x: usize, z: usize) -> f32 {
        let h = c.sample(x, z);
        let mut most = 0.0f32;
        if x + 1 < HEIGHT_SIDE {
            most = most.max((c.sample(x + 1, z) - h).abs());
        }
        if z + 1 < HEIGHT_SIDE {
            most = most.max((c.sample(x, z + 1) - h).abs());
        }
        most
    }

    fn sample_pos(c: &Chunk, x: usize, z: usize) -> Vec2 {
        c.key.origin() + Vec2::new(x as f32, z as f32) * HEIGHT_STEP
    }

    #[test]
    fn road_lookups_find_what_a_scan_of_every_leg_finds() {
        for seed in [1, 4, 9] {
            let r = Route::new(seed);
            let mut rng = Rng::new(seed);
            let last = *r.towns.last().expect("towns");
            for _ in 0..4000 {
                let along = if rng.chance(0.9) { r.towns[rng.below(r.towns.len())] } else { last * rng.range(-0.2, 1.2) };
                let p = along + Vec2::new(rng.range(-600.0, 600.0), rng.range(-600.0, 600.0));
                let scan = r.piece_among(p, 1..=r.towns.len() - 1);
                let piece = r.piece(p);
                assert_eq!((piece.leg, piece.along, piece.distance), (scan.leg, scan.along, scan.distance), "piece at {p:?}");
                let town = r
                    .towns
                    .iter()
                    .enumerate()
                    .map(|(i, t)| (i, t.distance(p)))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .expect("towns");
                assert_eq!(r.nearest_town(p), town, "town at {p:?}");
                let b = Aabb2::centered(p, Vec2::new(16.0, 16.0)).grow(ROAD_WIDTH);
                let roads: Vec<Road> = r
                    .path
                    .windows(2)
                    .filter(|w| {
                        let (lo, hi) = (Vec2::new(w[0].x.min(w[1].x), w[0].y.min(w[1].y)), Vec2::new(w[0].x.max(w[1].x), w[0].y.max(w[1].y)));
                        Aabb2 { min: lo, max: hi }.overlaps(&b)
                    })
                    .map(|w| Road { a: w[0], b: w[1] })
                    .collect();
                assert_eq!(r.roads_near(Aabb2::centered(p, Vec2::new(16.0, 16.0)), ROAD_WIDTH), roads, "roads at {p:?}");
                let river = r.rivers.values().find(|v| v.off_course(p) <= RIVER_HALF + RIVER_BANK + 30.0);
                assert_eq!(r.river_near(p, 30.0), river, "river at {p:?}");
            }
        }
    }

    #[test]
    fn heights_are_the_same_however_they_are_built_and_stay_in_bounds() {
        let route = Route::new(9);
        for k in ChunkKey::new(3, -2).around(2) {
            let c = generate(9, k, &route);
            assert!(c.within_limits(), "{k:?}");
            for (i, h) in c.heights.iter().enumerate() {
                let p = sample_pos(&c, i % HEIGHT_SIDE, i / HEIGHT_SIDE);
                assert_eq!(*h, height_at(9, &route, p));
            }
        }
        let p = Vec2::new(123.0, -77.0);
        assert_ne!(height_at(9, &route, p), height_at(10, &Route::new(10), p));
    }

    #[test]
    fn neighbouring_chunks_share_their_edge() {
        let route = Route::new(4);
        for k in ChunkKey::new(-6, 5).around(3) {
            let c = generate(4, k, &route);
            let east = generate(4, ChunkKey::new(k.x + 1, k.z), &route);
            let south = generate(4, ChunkKey::new(k.x, k.z + 1), &route);
            for i in 0..HEIGHT_SIDE {
                assert_eq!(c.sample(HEIGHT_SIDE - 1, i), east.sample(0, i));
                assert_eq!(c.sample(i, HEIGHT_SIDE - 1), south.sample(i, 0));
            }
        }
    }

    #[test]
    fn roads_and_towns_are_gentle() {
        let mut checked = 0;
        for seed in [1, 2, 3] {
            let route = Route::new(seed);
            let mut keys = BTreeSet::new();
            for w in route.path.windows(2).take(40) {
                for i in 0..=8 {
                    keys.insert(ChunkKey::of(w[0].lerp(w[1], i as f32 / 8.0)));
                }
            }
            for k in keys {
                let c = generate(seed, k, &route);
                for z in 0..HEIGHT_SIDE {
                    for x in 0..HEIGHT_SIDE {
                        let p = sample_pos(&c, x, z);
                        // A river's bed and banks cut the road, and a valley's walls.
                        let across_valley = route
                            .valleys
                            .get(&route.piece(p).leg)
                            .is_some_and(|v| v.place(p).0.abs() < VALLEY_RIM + HEIGHT_STEP);
                        let on_road = c.roads.iter().any(|r| r.distance(p) <= ROAD_WIDTH) && route.river_near(p, 2.0).is_none() && !across_valley;
                        let in_town = route.nearest_town(p).1 <= TOWN_RADIUS;
                        if on_road || in_town {
                            checked += 1;
                            let slope = rise(&c, x, z) / HEIGHT_STEP;
                            assert!(slope <= 0.3, "slope {slope} at {p:?} (seed {seed})");
                        }
                    }
                }
            }
        }
        assert!(checked > 1000, "{checked}");
    }

    #[test]
    fn the_hills_have_cliffs() {
        let seed = 42;
        let route = Route::new(seed);
        let cliff = (-40..40).flat_map(|z| (-40..40).map(move |x| ChunkKey::new(x * 3, z * 3))).any(|k| {
            if biome_at(seed, k.center()) != Biome::Hills {
                return false;
            }
            let c = generate(seed, k, &route);
            (0..HEIGHT_SIDE * HEIGHT_SIDE).any(|i| rise(&c, i % HEIGHT_SIDE, i / HEIGHT_SIDE) > 4.0)
        });
        assert!(cliff, "no Hills chunk holds a rise of more than 4 m");
    }

    #[test]
    fn the_map_reads_height_at_samples_and_between_them() {
        let mut map = Map::new(8);
        let key = ChunkKey::new(-3, 2);
        assert_eq!(map.height(key.center()), None);
        let c = map.ensure(key).clone();
        for (x, z) in [(0, 0), (5, 9), (15, 15), (0, 15)] {
            assert_eq!(map.height(sample_pos(&c, x, z)), Some(c.sample(x, z)));
        }
        let a = sample_pos(&c, 4, 7);
        let mid = a + Vec2::new(HEIGHT_STEP / 2.0, 0.0);
        let want = (c.sample(4, 7) + c.sample(5, 7)) / 2.0;
        assert!((map.height(mid).expect("loaded") - want).abs() < 1e-4);
        let centre = a + Vec2::new(HEIGHT_STEP / 2.0, HEIGHT_STEP / 2.0);
        let want = (c.sample(4, 7) + c.sample(5, 7) + c.sample(4, 8) + c.sample(5, 8)) / 4.0;
        assert!((map.height(centre).expect("loaded") - want).abs() < 1e-4);
        // The far edge belongs to the next chunk, and agrees with this one's
        // last samples once that chunk is built too.
        let edge = sample_pos(&c, HEIGHT_SIDE - 1, 3);
        assert_eq!(map.height(edge), None);
        map.ensure(ChunkKey::new(key.x + 1, key.z));
        assert_eq!(map.height(edge), Some(c.sample(HEIGHT_SIDE - 1, 3)));
    }

    #[test]
    fn legs_start_in_grassland_never_repeat_and_save_the_harsh_caves() {
        let mut seen = BTreeSet::new();
        for seed in 0..200 {
            let r = Route::new(seed);
            assert_eq!(r.legs.len(), MAX_TOWNS);
            assert_eq!(&r.legs[..2], &[Theme::Grassland, Theme::Grassland]);
            for (n, w) in r.legs.windows(2).enumerate().skip(1) {
                assert_ne!(w[0], w[1], "leg {} repeats (seed {seed})", n + 1);
            }
            for (n, t) in r.legs.iter().enumerate().take(Theme::HARSH_FROM) {
                assert!(!t.harsh(), "{t:?} on leg {n} (seed {seed})");
            }
            seen.extend(r.legs.iter().copied());
        }
        assert_eq!(seen.len(), Theme::ALL.len(), "every theme turns up");
    }

    #[test]
    fn a_leg_is_its_theme_from_road_to_wild_and_a_town_keeps_the_road_in() {
        let r = Route::new(21);
        for n in 1..8 {
            let (a, b) = (r.towns[n - 1], r.towns[n]);
            let mid = r.path[4 * (n - 1) + 2];
            assert_eq!(r.theme_at(mid), r.legs[n], "leg {n}'s middle");
            let side = (b - a).normalize_or_zero();
            let off = mid + Vec2::new(-side.y, side.x) * 60.0;
            assert_eq!(r.theme_at(off), r.legs[n], "off leg {n}'s road");
            assert_eq!(r.theme_at(b), r.legs[n], "town {n}");
            let chunk = generate(21, ChunkKey::of(mid), &r);
            assert_eq!(chunk.theme, r.legs[n]);
            if r.legs[n] != Theme::Grassland {
                assert_ne!(chunk.biome, Biome::Meadow, "{:?}", r.legs[n]);
            }
        }
    }

    /// The first leg of `theme` on the road of world `seed`, and that seed.
    fn leg_of(theme: Theme) -> (u64, Route, usize) {
        legs_of(theme).next().expect("some world has it")
    }

    /// The first leg of `theme` in each world that has one early on.
    fn legs_of(theme: Theme) -> impl Iterator<Item = (u64, Route, usize)> {
        (0..).filter_map(move |seed| {
            let r = Route::new(seed);
            let n = r.legs.iter().take(12).position(|t| *t == theme)?;
            Some((seed, r, n))
        })
    }

    /// Height samples of the chunks along leg `n`'s road, by where they lie.
    fn leg_samples(seed: u64, r: &Route, n: usize) -> Vec<(Vec2, f32, Chunk)> {
        let mut keys = BTreeSet::new();
        for w in r.path[4 * (n - 1)..=4 * n].windows(2) {
            for i in 0..=8 {
                for k in ChunkKey::of(w[0].lerp(w[1], i as f32 / 8.0)).around(1) {
                    keys.insert(k);
                }
            }
        }
        let mut out = Vec::new();
        for k in keys {
            let c = generate(seed, k, r);
            for i in 0..HEIGHT_SIDE * HEIGHT_SIDE {
                let p = sample_pos(&c, i % HEIGHT_SIDE, i / HEIGHT_SIDE);
                out.push((p, c.heights[i], c.clone()));
            }
        }
        out
    }

    #[test]
    fn a_snow_peak_climbs_to_a_pass_between_mountainsides() {
        let (seed, r, n) = leg_of(Theme::SnowPeak);
        let at = |t: f32| {
            let p = r.path[4 * (n - 1)].lerp(r.path[4 * n], t);
            let near = r.path[4 * (n - 1)..=4 * n]
                .windows(2)
                .map(|w| (w, segment_distance(p, w[0], w[1])))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .expect("pieces")
                .0;
            let q = near[0].lerp(near[1], 0.5);
            height_at(seed, &r, q)
        };
        let pass = at(0.5);
        assert!(pass > at(0.08) + 6.0 && pass > at(0.92) + 6.0, "pass {pass}");
        let mid = r.path[4 * (n - 1) + 2];
        let dir = (r.path[4 * (n - 1) + 3] - r.path[4 * (n - 1) + 1]).normalize_or_zero();
        let side = Vec2::new(-dir.y, dir.x);
        let slope = height_at(seed, &r, mid + side * 60.0) - height_at(seed, &r, mid + side * 12.0);
        assert!(slope > 10.0, "a mountainside {slope} m high to ski down");
    }

    #[test]
    fn a_cave_is_a_gorge_between_walls() {
        for theme in [Theme::SpiderCave, Theme::LavaCave, Theme::IceCave] {
            let (seed, r, n) = leg_of(theme);
            for i in 1..4 {
                let a = r.path[4 * (n - 1) + i];
                let dir = (r.path[4 * (n - 1) + i + 1] - r.path[4 * (n - 1) + i - 1]).normalize_or_zero();
                let side = Vec2::new(-dir.y, dir.x);
                let floor = height_at(seed, &r, a);
                for s in [-1.0, 1.0] {
                    let wall = height_at(seed, &r, a + side * (s * 26.0));
                    assert!(wall > floor + 15.0, "{theme:?} wall {wall} over {floor}");
                }
            }
        }
    }

    #[test]
    fn lava_runs_beside_the_road_but_never_on_it_or_in_town() {
        let (seed, r, n) = leg_of(Theme::LavaCave);
        let (mut lava, mut road) = (0, 0);
        for (p, _, c) in leg_samples(seed, &r, n) {
            let under = c.pool_at(p).is_some_and(|(k, _)| k == Pool::Lava);
            lava += usize::from(under);
            let on_road = r.piece(p).distance <= ROAD_WIDTH;
            road += usize::from(on_road);
            assert!(!(under && on_road), "lava on the road at {p:?}");
            assert!(!(under && r.nearest_town(p).1 <= TOWN_RADIUS), "lava in town at {p:?}");
        }
        assert!(lava > 20 && road > 100, "{lava} lava samples, {road} road");
    }

    #[test]
    fn a_river_cuts_the_road_deep_enough_to_swim_and_nowhere_else_floods() {
        let (seed, r, n) = leg_of(Theme::River);
        let river = r.rivers[&n];
        let mid = r.path[4 * (n - 1) + 2];
        let c = generate(seed, ChunkKey::of(mid), &r);
        let (kind, level) = c.pool_at(mid).expect("water where the road crosses");
        assert_eq!(kind, Pool::Water);
        assert!(c.height(mid) < level - 2.0, "deep enough to swim");
        for (p, _, c) in leg_samples(seed, &r, n) {
            if c.pool_at(p).is_some() {
                assert!(river.across(p) < RIVER_HALF + RIVER_BANK, "water off the river at {p:?}");
            }
        }
        for k in r.rivers.keys() {
            assert_eq!(r.legs[*k], Theme::River, "leg {k}");
        }
    }

    #[test]
    fn each_leg_breeds_its_own_beasts_and_guardian() {
        for theme in Theme::ALL.into_iter().filter(|t| *t != Theme::Grassland) {
            let (guardian, kin) = Species::guardian_of(theme);
            // Over a few such legs, so one leg's luck with its packs does
            // not decide.
            let mut seen = BTreeSet::new();
            for (seed, r, n) in legs_of(theme).take(3) {
                let mut map = Map::new(seed);
                let lair = r.lair(n).expect("lair");
                let spawns = map.ensure(ChunkKey::of(lair)).spawns.clone();
                assert!(
                    spawns.iter().any(|s| matches!(s, Spawn::Guardian { species, .. } if *species == guardian)),
                    "{theme:?}'s town is guarded by a {guardian:?}"
                );
                for (_, _, c) in leg_samples(seed, &r, n)
                    .iter()
                    .step_by(HEIGHT_SIDE * HEIGHT_SIDE)
                    .filter(|s| s.2.theme == theme)
                {
                    for s in &c.spawns {
                        if let Spawn::Pack { species, at, .. } = s {
                            seen.insert(*species);
                            if theme == Theme::River && *species == Species::Crocodile {
                                assert_eq!(c.pool_at(*at).map(|p| p.0), Some(Pool::Water), "a crocodile starts in the water");
                            }
                        }
                    }
                }
            }
            assert!(seen.contains(&kin), "{theme:?} breeds {kin:?}: {seen:?}");
            let strays = [Species::Deer, Species::Fox, Species::Stag];
            if theme.cave() {
                assert!(seen.iter().all(|s| !strays.contains(s)), "{theme:?}: {seen:?}");
            }
        }
    }

    #[test]
    fn a_valley_falls_from_a_cliff_top_to_its_floor_and_rises_to_a_lower_far_rim() {
        let (seed, r, n) = leg_of(Theme::Valley);
        let v = r.valleys[&n];
        let at = |along: f32| height_at(seed, &r, v.center + v.ahead * along);
        let (near, far) = v.rims();
        let (top, floor, other) = (at(near), at(0.0), at(far));
        assert!((25.0..=35.0).contains(&(top - floor)), "a {} m drop", top - floor);
        assert!((10.0..=15.0).contains(&(top - other)), "the far rim {} m lower", top - other);
        assert!((50.0..=80.0).contains(&(far - near)), "{} m across", far - near);
        let steepest = (0..8).map(|i| (at(near + i as f32) - at(near + i as f32 + 1.0)).abs()).fold(0.0, f32::max);
        assert!(steepest > 2.0, "a cliff, not a slope: {steepest}");
        assert!(at(near - 6.0) > top - 1.0, "the road tops out before the edge");

        let rack = v.rack();
        let c = generate(seed, ChunkKey::of(rack), &r);
        assert_eq!(c.props.iter().filter(|p| p.kind == PropKind::RobeRack).count(), 1);
        assert!(r.piece(rack).distance < RACK_REACH - ROAD_WIDTH, "beside the road, in reach from all of it");
        assert!(height_at(seed, &r, rack) > top - 1.0, "on the cliff top");
    }

    /// From the cliff top `back` metres short of the near rim, walks off
    /// turned `off` radians from the road, with a level 1 robe: how far
    /// past the valley's middle it landed, and how high.
    fn glide_over(seed: u64, v: Valley, back: f32, off: f32) -> (f32, f32) {
        use crate::physics::{Motion, step};
        let mut map = Map::new(seed);
        for i in -3..=4 {
            for k in ChunkKey::of(v.center + v.ahead * (i as f32 * 25.0)).around(2) {
                map.ensure(k);
            }
        }
        let start = v.center + v.ahead * (v.rims().0 - back);
        let mut b = crate::model::Body {
            pos: start,
            z: map.height(start).expect("built"),
            ..Default::default()
        };
        let input = crate::model::Input {
            mv: Vec2::new(1.0, 0.0),
            yaw: yaw_of(v.ahead) + off,
            ..Default::default()
        };
        let mut glided = false;
        for _ in 0..60 * crate::TICK_HZ {
            let (next, landed) = step(b, &input, Motion::hero(5.0, false, &crate::item::Equipment::default(), Some(1)), &map);
            b = next;
            glided |= b.gliding;
            if glided && landed.is_some() {
                return (v.place(b.pos).0, b.z);
            }
        }
        panic!("never landed: {b:?}");
    }

    #[test]
    fn a_level_one_robe_walked_off_along_the_road_clears_the_valley_and_one_at_a_slant_falls_short() {
        let (seed, r, n) = leg_of(Theme::Valley);
        let v = r.valleys[&n];
        let floor = height_at(seed, &r, v.center);
        let (along, z) = glide_over(seed, v, 6.0, 0.0);
        assert!(along > v.rims().1 && z > floor + 5.0, "over the far rim: {along} m along, {z} m up");
        let (along, z) = glide_over(seed, v, 6.0, 0.9);
        assert!(along < v.rims().1 && z < floor + 3.0, "short, on the floor: {along} m along, {z} m up");
    }

    /// Every chunk within three of the road through the first `legs` legs
    /// of `seed`'s world: towns, lairs, every theme, rivers, and sites.
    fn road_band(seed: u64, legs: usize) -> (Route, BTreeSet<ChunkKey>) {
        let route = Route::new(seed);
        let keys = route.path[..=4 * legs].iter().flat_map(|&p| ChunkKey::of(p).around(3)).collect();
        (route, keys)
    }

    /// FNV-1a over everything a chunk holds, spawns included.
    fn fingerprint(chunks: impl Iterator<Item = Chunk>) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for c in chunks {
            for b in format!("{c:?}").bytes() {
                h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        h
    }

    #[test]
    fn the_world_generates_exactly_as_it_always_has() {
        let mut themes = BTreeSet::new();
        let mut sites = BTreeSet::new();
        let mut got = Vec::new();
        for seed in [1, 7, 42] {
            let (route, keys) = road_band(seed, 8);
            let chunks: Vec<Chunk> = keys.iter().map(|&k| generate(seed, k, &route)).collect();
            themes.extend(chunks.iter().map(|c| c.theme));
            sites.extend(chunks.iter().flat_map(|c| c.sites.iter().map(|s| s.kind.name())));
            let wild = fingerprint(chunks.iter().filter(|c| c.sites.is_empty()).cloned());
            got.push((wild, fingerprint(chunks.into_iter())));
        }
        assert_eq!(themes.len(), Theme::ALL.len(), "the sample covers every theme: {themes:?}");
        assert_eq!(sites.len(), 6, "the sample covers every site kind: {sites:?}");
        // Per seed: the chunks without a site, then every chunk. Change these
        // only on purpose: a new piece, or a changed table, moves the world
        // under every saved seed.
        let want = [
            (5_233_624_542_721_877_336, 10_400_194_418_369_647_219),
            (9_737_281_696_329_959_292, 14_714_941_239_870_844_033),
            (2_020_377_507_471_386_619, 15_434_986_893_821_842_407),
        ];
        assert_eq!(got, want, "saved worlds would change");
    }

    #[test]
    fn a_pinned_piece_stands_whole_beside_the_road_once_per_world() {
        for seed in [1, 7, 42] {
            let route = Route::new(seed);
            let content = content::get();
            let gate = content.pieces.iter().find(|p| p.name == "fallen_gate").expect("embedded");
            let Place::Pinned { leg, along, off } = gate.place else { panic!("pinned") };
            let (anchor, _) = route.beside(leg, along, off).expect("on the road");
            let road = route.piece(anchor).distance;
            assert!((road - off).abs() < 1.0, "{off} m from the road, not {road}");
            let chunks: Vec<Chunk> = ChunkKey::of(anchor).around(2).into_iter().map(|k| generate(seed, k, &route)).collect();
            let near = |kind: PropKind| {
                chunks
                    .iter()
                    .flat_map(|c| &c.props)
                    .filter(|p| p.kind == kind && p.pos.distance(anchor) <= gate.reach() + 0.01)
                    .count()
            };
            assert_eq!(near(PropKind::Pillar), 4, "every column, across chunk edges (seed {seed})");
            assert_eq!(near(PropKind::Chest), 1);
            let sites: Vec<&Site> = chunks.iter().flat_map(|c| &c.sites).filter(|s| s.pos == anchor).collect();
            assert_eq!(sites.len(), 1, "one site on the map");
            let trees = chunks
                .iter()
                .flat_map(|c| &c.props)
                .filter(|p| matches!(p.kind, PropKind::Tree(_) | PropKind::Pine(_) | PropKind::Bush));
            assert!(trees.into_iter().all(|t| t.pos.distance(anchor) >= gate.clear), "its ground stays clear");
        }
    }

    #[test]
    fn beasts_grow_stronger_along_the_road() {
        let r = Route::new(3);
        assert_eq!(r.level_at(r.towns[0]), 1);
        assert!(r.level_at(r.towns[5]) > r.level_at(r.towns[1]));
    }
}
