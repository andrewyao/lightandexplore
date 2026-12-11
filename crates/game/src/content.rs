//! The world's tuning tables and set pieces, read from the RON files in
//! `content/`. They are embedded at build time, so the room, the Worker,
//! and tests all generate from the same copy. A native server may `set`
//! another copy, read from disk, while it runs.

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, RwLock};

use serde::Deserialize;

use crate::beast::Species;
use crate::item::Material;
use crate::world::{Biome, MAX_TOWNS, PropKind, SiteKind, Theme};

#[derive(Debug)]
pub struct Content {
    pub scenery: Scenery,
    pub packs: Packs,
    pub sites: Sites,
    /// In file-name order.
    pub pieces: Vec<SetPiece>,
}

/// The text of every content file, by name.
#[derive(Clone, Debug)]
pub struct Files {
    pub scenery: String,
    pub packs: String,
    pub sites: String,
    /// Each piece's file stem and text.
    pub pieces: Vec<(String, String)>,
}

/// The chance that one cell of a chunk grows each kind of scenery.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenery {
    open: BTreeMap<Biome, Growth>,
    cave: Growth,
    floor: BTreeMap<Theme, Floor>,
}

#[derive(Copy, Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Growth {
    pub trees: f32,
    pub bushes: f32,
    pub rocks: f32,
    /// How much the trees gather into groves with clearings between, 0 to
    /// 1: 0 spreads them evenly, 1 leaves the clearings bare. The mean
    /// stays `trees` either way.
    #[serde(default)]
    pub cluster: f32,
}

#[derive(Copy, Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Floor {
    pub spires: f32,
    pub crystals: f32,
    pub webs: f32,
}

impl Scenery {
    /// What grows in the open, or on any cave's walls.
    pub fn growth(&self, theme: Theme, biome: Biome) -> Growth {
        if theme.cave() {
            self.cave
        } else {
            self.open[&biome]
        }
    }

    /// What grows on a cave's floor by the road.
    pub fn floor(&self, theme: Theme) -> Floor {
        self.floor.get(&theme).copied().unwrap_or_default()
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Packs {
    pub chance: f32,
    rows: Vec<PackRow>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PackRow {
    #[serde(default)]
    themes: Vec<Theme>,
    #[serde(default)]
    biomes: Vec<Biome>,
    #[serde(default = "any_roll")]
    roll: (usize, usize),
    #[serde(default)]
    river: bool,
    species: Species,
    count: u8,
    #[serde(default)]
    extra: u8,
}

/// Rolls for a pack are below this.
pub const PACK_ROLLS: usize = 6;

fn any_roll() -> (usize, usize) {
    (0, PACK_ROLLS - 1)
}

impl PackRow {
    fn fits(&self, theme: Theme, biome: Biome, river: bool, roll: usize) -> bool {
        (self.themes.is_empty() || self.themes.contains(&theme))
            && (self.biomes.is_empty() || self.biomes.contains(&biome))
            && (self.roll.0..=self.roll.1).contains(&roll)
            && (!self.river || river)
    }
}

impl Packs {
    /// Who roams, and how many, by a `roll` below `PACK_ROLLS` and an
    /// `extra` that adds up to each row's own `extra`.
    pub fn pick(&self, theme: Theme, biome: Biome, river: bool, roll: usize, extra: usize) -> (Species, usize) {
        let row = self
            .rows
            .iter()
            .find(|r| r.fits(theme, biome, river, roll))
            .expect("checked on load: every case has a row");
        (row.species, usize::from(row.count) + extra.min(usize::from(row.extra)))
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sites {
    pub chance: f32,
    pub min_town: f32,
    pub min_road: f32,
    ores: Vec<Ores>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ores {
    up_to: u8,
    ores: Vec<Material>,
}

impl Sites {
    /// The ores a vein at `level` may hold.
    pub fn ores(&self, level: u8) -> &[Material] {
        &self
            .ores
            .iter()
            .find(|o| level <= o.up_to)
            .expect("checked on load: the last row reaches 255")
            .ores
    }
}

/// A hand-made layout of props and beasts, set into the generated world
/// about an anchor. Offsets are in metres, +z away from the road for a
/// pinned piece, else world +z.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPiece {
    #[serde(skip)]
    pub name: String,
    /// What the map calls it, if anything.
    #[serde(default)]
    pub site: Option<SiteKind>,
    pub place: Place,
    /// Random scenery keeps this far from the anchor.
    pub clear: f32,
    #[serde(default)]
    pub props: Vec<PieceProp>,
    #[serde(default)]
    pub spawns: Vec<PieceSpawn>,
}

#[derive(Copy, Clone, Debug, Deserialize)]
pub enum Place {
    /// A side goal, now and then, away from road and town: picked by
    /// `weight` among the scattered pieces.
    Scatter { weight: usize },
    /// Once per world, `off` metres to the side of the road (positive to
    /// its right, walking toward the town), `along` the way through leg
    /// `leg` (1 is the road from the first town to the second).
    Pinned { leg: usize, along: f32, off: f32 },
}

#[derive(Copy, Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PieceProp {
    pub make: Make,
    pub at: (f32, f32),
    #[serde(default)]
    pub yaw: f32,
    #[serde(default = "unit_size")]
    pub size: (f32, f32, f32),
    /// A height rolled between these, in place of `size`'s.
    #[serde(default)]
    pub tall: Option<(f32, f32)>,
}

fn unit_size() -> (f32, f32, f32) {
    (1.0, 1.0, 1.0)
}

#[derive(Copy, Clone, Debug, Deserialize)]
pub enum Make {
    Prop(PropKind),
    /// An ore rock of what the spot's level turns up (`sites.ron`).
    VeinOre,
}

#[derive(Copy, Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PieceSpawn {
    pub at: (f32, f32),
    pub who: Who,
    #[serde(default = "one")]
    pub count: u8,
    /// Levels over the spot's own.
    #[serde(default)]
    pub level: u8,
}

fn one() -> u8 {
    1
}

#[derive(Copy, Clone, Debug, Deserialize)]
pub enum Who {
    Beast(Species),
    /// The leg's own beasts, as a camp keeps them.
    CampFollower,
    CampLeader,
    /// A hero of any class, to recruit.
    Wanderer,
}

/// The farthest a scattered piece may reach from its anchor, which keeps it
/// inside the anchor's chunk.
pub const SCATTER_REACH: f32 = 10.0;

impl Content {
    /// Parses and checks every file, or says what is wrong and where.
    pub fn parse(files: &Files) -> Result<Content, String> {
        let read = |name: &str, e: ron::error::SpannedError| format!("{name}: {e}");
        let mut pieces = Vec::new();
        for (name, text) in &files.pieces {
            let mut piece: SetPiece = ron::from_str(text).map_err(|e| read(&format!("pieces/{name}.ron"), e))?;
            piece.name.clone_from(name);
            pieces.push(piece);
        }
        let content = Content {
            scenery: ron::from_str(&files.scenery).map_err(|e| read("scenery.ron", e))?,
            packs: ron::from_str(&files.packs).map_err(|e| read("packs.ron", e))?,
            sites: ron::from_str(&files.sites).map_err(|e| read("sites.ron", e))?,
            pieces,
        };
        content.check()?;
        Ok(content)
    }

    /// The sum of the scattered pieces' weights: roll below it for
    /// `scattered`.
    pub fn scatter_weight(&self) -> usize {
        self.pieces
            .iter()
            .map(|p| match p.place {
                Place::Scatter { weight } => weight,
                Place::Pinned { .. } => 0,
            })
            .sum()
    }

    pub fn scattered(&self, mut roll: usize) -> &SetPiece {
        for p in &self.pieces {
            if let Place::Scatter { weight } = p.place {
                if roll < weight {
                    return p;
                }
                roll -= weight;
            }
        }
        unreachable!("roll {roll} past the weights")
    }

    fn check(&self) -> Result<(), String> {
        for b in Biome::ALL {
            if !self.scenery.open.contains_key(&b) {
                return Err(format!("scenery.ron: no `open` growth for {b:?}"));
            }
        }
        for t in Theme::ALL {
            for b in Biome::ALL {
                for river in [false, true] {
                    for roll in 0..PACK_ROLLS {
                        if !self.packs.rows.iter().any(|r| r.fits(t, b, river, roll)) {
                            return Err(format!("packs.ron: no row fits {t:?} {b:?} river {river} roll {roll}"));
                        }
                    }
                }
            }
        }
        if self.scatter_weight() == 0 {
            return Err("pieces/: the scattered pieces' weights sum to 0".into());
        }
        for p in &self.pieces {
            p.check().map_err(|e| format!("pieces/{}.ron: {e}", p.name))?;
        }
        if self.sites.ores.last().is_none_or(|o| o.up_to != u8::MAX) {
            return Err("sites.ron: the last `ores` row must reach up_to: 255".into());
        }
        if self.sites.ores.iter().any(|o| o.ores.is_empty()) {
            return Err("sites.ron: an `ores` row is empty".into());
        }
        Ok(())
    }
}

impl SetPiece {
    /// The farthest any of its props or spawns lies from its anchor.
    pub fn reach(&self) -> f32 {
        let ats = self.props.iter().map(|p| p.at).chain(self.spawns.iter().map(|s| s.at));
        ats.map(|(x, z)| x.hypot(z)).fold(0.0, f32::max)
    }

    fn check(&self) -> Result<(), String> {
        if !(self.clear.is_finite() && self.clear >= 0.0) {
            return Err(format!("clear {} is not a distance", self.clear));
        }
        let ats = self.props.iter().map(|p| p.at).chain(self.spawns.iter().map(|s| s.at));
        for (x, z) in ats {
            if !(x.is_finite() && z.is_finite()) {
                return Err(format!("({x}, {z}) is not a place"));
            }
            if matches!(self.place, Place::Scatter { .. }) && x.hypot(z) > SCATTER_REACH {
                return Err(format!("({x}, {z}) is past the {SCATTER_REACH} m a scattered piece may reach"));
            }
        }
        for p in &self.props {
            if let Make::Prop(PropKind::Gate { .. }) = p.make {
                return Err("a gate belongs to a town, not a piece".into());
            }
            let (x, y, z) = p.size;
            let tall = p.tall.map_or((y, y), |t| t);
            if ![x, y, z, tall.0, tall.1].iter().all(|v| v.is_finite() && *v > 0.0) || tall.0 > tall.1 {
                return Err(format!("{:?} at {:?} has a bad size", p.make, p.at));
            }
        }
        if let Place::Pinned { leg, along, off } = self.place {
            if !(1..MAX_TOWNS).contains(&leg) {
                return Err(format!("leg {leg} is not between 1 and {}", MAX_TOWNS - 1));
            }
            if !(0.0..=1.0).contains(&along) || !off.is_finite() {
                return Err(format!("along {along} must lie in [0, 1], and off {off} be a number"));
            }
        }
        Ok(())
    }
}

/// The files the build embeds.
pub fn embedded() -> Files {
    let pieces: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/pieces.rs"));
    Files {
        scenery: include_str!("../content/scenery.ron").into(),
        packs: include_str!("../content/packs.ron").into(),
        sites: include_str!("../content/sites.ron").into(),
        pieces: pieces.iter().map(|(n, t)| ((*n).into(), (*t).into())).collect(),
    }
}

static CURRENT: LazyLock<RwLock<Arc<Content>>> = LazyLock::new(|| {
    let content = Content::parse(&embedded()).unwrap_or_else(|e| panic!("embedded content: {e}"));
    RwLock::new(Arc::new(content))
});

/// The content the world generates from now.
pub fn get() -> Arc<Content> {
    CURRENT.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Generates from `content` from now on. Chunks already built keep theirs.
pub fn set(content: Content) {
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(content);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_with(packs: &str) -> Result<Content, String> {
        Content::parse(&Files {
            packs: packs.into(),
            ..embedded()
        })
    }

    fn with_piece(name: &str, text: &str) -> Result<Content, String> {
        let mut files = embedded();
        files.pieces.push((name.into(), text.into()));
        Content::parse(&files)
    }

    #[test]
    fn the_embedded_content_loads_every_piece() {
        let c = get();
        let names: Vec<&str> = c.pieces.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["camp", "fallen_gate", "ruin", "shrine", "vein", "wanderer"]);
        assert_eq!(c.scatter_weight(), 10);
    }

    #[test]
    fn a_scattered_piece_that_would_spill_out_of_its_chunk_is_refused() {
        let wide = "(place: Scatter(weight: 1), clear: 5.0, props: [(make: Prop(Chest), at: (9.0, 9.0))])";
        let err = with_piece("wide", wide).expect_err("too wide");
        assert!(err.starts_with("pieces/wide.ron") && err.contains("past the"), "{err}");
    }

    #[test]
    fn a_piece_pinned_past_the_last_leg_is_refused() {
        let far = "(place: Pinned(leg: 64, along: 0.5, off: 10.0), clear: 5.0)";
        assert!(with_piece("far", far).expect_err("no leg 64").contains("leg 64"));
    }

    #[test]
    fn a_pack_table_missing_a_case_is_refused_by_name() {
        let gap = "(chance: 0.45, rows: [(biomes: [Meadow], species: Deer, count: 1)])";
        let err = parse_with(gap).expect_err("Forest has no row");
        assert!(err.contains("no row fits") && err.contains("Forest"), "{err}");
    }

    #[test]
    fn a_misspelt_field_is_refused() {
        let typo = "(chance: 0.45, rowz: [])";
        assert!(parse_with(typo).expect_err("typo").starts_with("packs.ron"));
    }
}
