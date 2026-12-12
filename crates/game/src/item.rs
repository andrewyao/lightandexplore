//! Gear, potions, materials, and what a hero carries.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::rng::Rng;
use crate::stats::Class;

pub const BACKPACK: usize = 30;
pub const MAX_AFFIXES: usize = 6;
pub const MAX_POTIONS: u16 = 20;
pub const MAX_MATERIAL: u16 = 999;
pub const MAX_GOLD: u32 = 10_000_000;
/// The most a weapon can be enhanced.
pub const MAX_PLUS: u8 = 10;
/// How much each plus adds to a weapon's own stats, and never less than 1.
const PER_PLUS: f32 = 0.12;
/// How brightly the mightiest weapon glows in a hero's hand.
pub const MAX_GLOW: u8 = 10;

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Slot {
    MainHand,
    OffHand,
    Head,
    Body,
    Gloves,
    Boots,
    Ring1,
    Ring2,
    Amulet,
}

impl Slot {
    pub const ALL: [Slot; 9] = [
        Slot::MainHand,
        Slot::OffHand,
        Slot::Head,
        Slot::Body,
        Slot::Gloves,
        Slot::Boots,
        Slot::Ring1,
        Slot::Ring2,
        Slot::Amulet,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Slot::MainHand => "Main hand",
            Slot::OffHand => "Off hand",
            Slot::Head => "Head",
            Slot::Body => "Body",
            Slot::Gloves => "Gloves",
            Slot::Boots => "Boots",
            Slot::Ring1 | Slot::Ring2 => "Ring",
            Slot::Amulet => "Amulet",
        }
    }
}

/// What kind of thing an item is.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Base {
    Sword,
    Axe,
    /// 刀: a single-edged blade.
    Blade,
    Shield,
    Staff,
    Bow,
    Gun,
    MachineGun,
    Wrench,
    /// Forged by mechanics only.
    FlameThrower,
    /// Forged by mechanics only.
    ArcGun,
    Cap,
    Helm,
    Robe,
    Leather,
    Plate,
    Gloves,
    Gauntlets,
    Boots,
    Greaves,
    Ring,
    Amulet,
    /// Forged by mechanics only: a slow slug through every beast in line.
    Railgun,
    /// Forged by mechanics only: a slow rocket that bursts where it lands.
    RocketLauncher,
    /// Worn on the hands: climbs cliffs at more than twice the pace.
    ClimbingPicks,
    /// Carried, never worn: opens over a long drop and glides its bearer
    /// down. Only a valley's rack gives one.
    FlyingRobe,
    /// 风火轮: a burning wheel under each foot. Worn on the feet: rolls
    /// over the ground far faster than any boot walks.
    WindFireWheels,
}

/// How a weapon attacks.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Attack {
    /// Seconds between attacks at haste 1.
    pub every: f32,
    /// Damage multiplier.
    pub power: f32,
    pub kind: Reach,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Reach {
    /// Strikes whatever is within `range` and `arc` radians either side.
    Melee { range: f32, arc: f32 },
    /// Fires a shot flying at `speed` up to `range`.
    Shot {
        range: f32,
        speed: f32,
        /// Radians of random spread.
        spread: f32,
        look: ShotLook,
        impact: Impact,
    },
}

/// What a shot does when it meets a beast.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Impact {
    /// Strikes the first beast and stops.
    Single,
    /// Strikes every beast along its line.
    Pierce,
    /// Bursts over this radius where it ends, striking everything in it.
    Burst(f32),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShotLook {
    Arrow,
    Bullet,
    Bolt,
    Flame,
    Spark,
    Bomb,
    /// A railgun's slug.
    Slug,
    Rocket,
}

impl Base {
    pub const WEAPONS: [Base; 13] = [
        Base::Sword,
        Base::Axe,
        Base::Blade,
        Base::Shield,
        Base::Staff,
        Base::Bow,
        Base::Gun,
        Base::MachineGun,
        Base::Wrench,
        Base::FlameThrower,
        Base::ArcGun,
        Base::Railgun,
        Base::RocketLauncher,
    ];

    pub const ALL: [Base; 27] = [
        Base::Sword,
        Base::Axe,
        Base::Blade,
        Base::Shield,
        Base::Staff,
        Base::Bow,
        Base::Gun,
        Base::MachineGun,
        Base::Wrench,
        Base::FlameThrower,
        Base::ArcGun,
        Base::Cap,
        Base::Helm,
        Base::Robe,
        Base::Leather,
        Base::Plate,
        Base::Gloves,
        Base::Gauntlets,
        Base::Boots,
        Base::Greaves,
        Base::Ring,
        Base::Amulet,
        Base::Railgun,
        Base::RocketLauncher,
        Base::ClimbingPicks,
        Base::FlyingRobe,
        Base::WindFireWheels,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Base::Sword => "Sword",
            Base::Axe => "Axe",
            Base::Blade => "Blade",
            Base::Shield => "Shield",
            Base::Staff => "Staff",
            Base::Bow => "Bow",
            Base::Gun => "Gun",
            Base::MachineGun => "Machine Gun",
            Base::Wrench => "Wrench",
            Base::FlameThrower => "Flame Thrower",
            Base::ArcGun => "Arc Gun",
            Base::Cap => "Cap",
            Base::Helm => "Helm",
            Base::Robe => "Robe",
            Base::Leather => "Leather Armor",
            Base::Plate => "Plate Armor",
            Base::Gloves => "Gloves",
            Base::Gauntlets => "Gauntlets",
            Base::Boots => "Boots",
            Base::Greaves => "Greaves",
            Base::Ring => "Ring",
            Base::Amulet => "Amulet",
            Base::Railgun => "Railgun",
            Base::RocketLauncher => "Rocket Launcher",
            Base::ClimbingPicks => "Climbing Picks",
            Base::FlyingRobe => "Flying Robe",
            Base::WindFireWheels => "Wind Fire Wheels",
        }
    }

    /// Where it is worn, if it is worn at all. Rings go in either ring
    /// slot.
    pub fn slot(self) -> Option<Slot> {
        Some(match self {
            Base::Shield => Slot::OffHand,
            Base::Cap | Base::Helm => Slot::Head,
            Base::Robe | Base::Leather | Base::Plate => Slot::Body,
            Base::Gloves | Base::Gauntlets | Base::ClimbingPicks => Slot::Gloves,
            Base::Boots | Base::Greaves | Base::WindFireWheels => Slot::Boots,
            Base::Ring => Slot::Ring1,
            Base::Amulet => Slot::Amulet,
            Base::FlyingRobe => return None,
            _ => Slot::MainHand,
        })
    }

    pub fn is_weapon(self) -> bool {
        self.slot() == Some(Slot::MainHand)
    }

    /// Whether beasts drop it, chests hold it, and smiths forge it: all
    /// that is worn. A flying robe comes only from a valley's rack.
    pub fn made(self) -> bool {
        self.slot().is_some()
    }

    pub fn ranged(self) -> bool {
        matches!(self.attack().kind, Reach::Shot { .. }) && self.is_weapon()
    }

    /// Whether `class` may use it. Armour and jewellery suit anyone.
    pub fn usable_by(self, class: Class) -> bool {
        match self {
            Base::Sword | Base::Axe | Base::Blade => {
                matches!(class, Class::Fighter | Class::Mechanic)
            }
            Base::Shield => class == Class::Fighter,
            Base::Staff => class == Class::Healer,
            Base::Bow | Base::MachineGun => class == Class::Archer,
            Base::Gun => matches!(class, Class::Archer | Class::Mechanic),
            Base::Wrench
            | Base::FlameThrower
            | Base::ArcGun
            | Base::Railgun
            | Base::RocketLauncher => class == Class::Mechanic,
            _ => true,
        }
    }

    /// The attack it makes in the main hand. Bare hands punch.
    pub fn attack(self) -> Attack {
        let melee = |every, power, range, arc| Attack {
            every,
            power,
            kind: Reach::Melee { range, arc },
        };
        let shot = |every, power, range, speed, spread, look, impact| Attack {
            every,
            power,
            kind: Reach::Shot {
                range,
                speed,
                spread,
                look,
                impact,
            },
        };
        use Impact::{Burst, Pierce, Single};
        match self {
            Base::Sword => melee(0.6, 1.0, 2.2, 1.0),
            Base::Axe => melee(0.9, 1.5, 2.3, 1.2),
            Base::Blade => melee(0.5, 0.9, 2.1, 0.9),
            Base::Wrench => melee(0.7, 1.0, 2.0, 0.9),
            Base::Staff => shot(0.8, 0.8, 16.0, 22.0, 0.02, ShotLook::Bolt, Single),
            Base::Bow => shot(0.8, 1.1, 26.0, 34.0, 0.01, ShotLook::Arrow, Single),
            Base::Gun => shot(0.6, 1.0, 22.0, 60.0, 0.03, ShotLook::Bullet, Single),
            Base::MachineGun => shot(0.15, 0.35, 20.0, 60.0, 0.09, ShotLook::Bullet, Single),
            Base::FlameThrower => shot(0.12, 0.3, 7.0, 14.0, 0.25, ShotLook::Flame, Single),
            Base::ArcGun => shot(0.5, 1.3, 18.0, 45.0, 0.0, ShotLook::Spark, Single),
            Base::Railgun => shot(1.6, 3.2, 40.0, 120.0, 0.0, ShotLook::Slug, Pierce),
            Base::RocketLauncher => shot(1.8, 2.4, 28.0, 22.0, 0.02, ShotLook::Rocket, Burst(3.5)),
            _ => melee(0.7, 0.6, 1.8, 0.8),
        }
    }

    /// Damage, armour, and the like it gives at item level 1, before grade.
    fn implicit(self) -> &'static [(Stat, i16)] {
        match self {
            Base::Sword => &[(Stat::Attack, 6)],
            Base::Axe => &[(Stat::Attack, 9)],
            Base::Blade => &[(Stat::Attack, 5), (Stat::Crit, 3)],
            Base::Shield => &[(Stat::Defense, 6), (Stat::MaxHp, 15)],
            Base::Staff => &[(Stat::Heal, 6), (Stat::Attack, 2)],
            Base::Bow => &[(Stat::Attack, 6)],
            Base::Gun => &[(Stat::Attack, 7)],
            Base::MachineGun => &[(Stat::Attack, 4)],
            Base::Wrench => &[(Stat::Attack, 4), (Stat::Defense, 2)],
            Base::FlameThrower => &[(Stat::Attack, 8)],
            Base::ArcGun => &[(Stat::Attack, 10)],
            Base::Railgun => &[(Stat::Attack, 14)],
            Base::RocketLauncher => &[(Stat::Attack, 12)],
            Base::Cap => &[(Stat::Defense, 2), (Stat::MaxBlood, 6)],
            Base::Helm => &[(Stat::Defense, 4)],
            Base::Robe => &[(Stat::Defense, 3), (Stat::MaxBlood, 12)],
            Base::Leather => &[(Stat::Defense, 5), (Stat::Dodge, 2)],
            Base::Plate => &[(Stat::Defense, 9), (Stat::Speed, -3)],
            Base::Gloves => &[(Stat::Defense, 1), (Stat::Haste, 3)],
            Base::Gauntlets => &[(Stat::Defense, 3)],
            Base::ClimbingPicks => &[(Stat::Defense, 1)],
            Base::Boots => &[(Stat::Defense, 1), (Stat::Speed, 4)],
            Base::Greaves => &[(Stat::Defense, 3)],
            Base::WindFireWheels => &[],
            Base::Ring | Base::Amulet | Base::FlyingRobe => &[],
        }
    }

    /// What the forge needs to make it.
    pub fn recipe(self) -> Recipe {
        let r = |bulk, extra, mechanic_only| Recipe {
            bulk,
            extra,
            mechanic_only,
        };
        match self {
            Base::Railgun => r(12, &[(Material::DarkCrystal, 4), (Material::ColdCopper, 6)], true),
            Base::RocketLauncher => r(12, &[(Material::BlackIron, 4), (Material::RedCopper, 6)], true),
            Base::FlameThrower | Base::ArcGun => r(8, &[], true),
            Base::Plate | Base::MachineGun => r(6, &[], false),
            Base::Ring | Base::Amulet => r(3, &[], false),
            _ => r(4, &[], false),
        }
    }
}

/// What forging a base takes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    /// How much of the smith's chosen material goes in.
    pub bulk: u16,
    /// Further materials it always needs, whatever the chosen one.
    pub extra: &'static [(Material, u16)],
    /// Only a mechanic can make it, so no merchant sells it.
    pub mechanic_only: bool,
}

impl Recipe {
    /// Everything forging it from `chosen` takes.
    pub fn cost(&self, chosen: Material) -> Cost {
        Cost::new(
            std::iter::once((chosen, self.bulk)).chain(self.extra.iter().copied()),
            0,
        )
    }
}

/// Materials and gold that some work at the anvil takes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    pub materials: BTreeMap<Material, u16>,
    pub gold: u32,
}

impl Cost {
    /// Sums any material named twice.
    pub fn new(materials: impl IntoIterator<Item = (Material, u16)>, gold: u32) -> Cost {
        let mut out = BTreeMap::new();
        for (m, n) in materials {
            *out.entry(m).or_insert(0u16) += n;
        }
        Cost {
            materials: out,
            gold,
        }
    }

    /// The first material `pack` lacks enough of, else none.
    pub fn short(&self, pack: &Pack) -> Option<(Material, u16)> {
        self.materials
            .iter()
            .find(|(m, n)| pack.material(**m) < **n)
            .map(|(m, n)| (*m, *n))
    }

    /// Each material as "4 Dark Crystal 玄晶", then the gold.
    pub fn lines(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .materials
            .iter()
            .map(|(m, n)| format!("{n} {}", m.name()))
            .collect();
        if self.gold > 0 {
            out.push(format!("{} gold", self.gold));
        }
        out
    }
}

/// How well an item was made. Forging follows 锻刀武者: crude to spirit,
/// and past spirit the divine work only a mechanic's anvil turns out.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Grade {
    /// 粗制
    Crude,
    /// 凡品
    Mundane,
    /// 良品
    Fine,
    /// 上品
    Superior,
    /// 灵品: carries 灵韵, spirit resonance.
    Spirit,
    /// 神品: forged, never found. Needs near-perfect strikes, the top
    /// materials, and a smith of real dexterity and spirit.
    Divine,
}

impl Grade {
    pub const ALL: [Grade; 6] = [
        Grade::Crude,
        Grade::Mundane,
        Grade::Fine,
        Grade::Superior,
        Grade::Spirit,
        Grade::Divine,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Grade::Crude => "Crude 粗制",
            Grade::Mundane => "Mundane 凡品",
            Grade::Fine => "Fine 良品",
            Grade::Superior => "Superior 上品",
            Grade::Spirit => "Spirit 灵品",
            Grade::Divine => "Divine 神品",
        }
    }

    /// Multiplies the base's own stats.
    fn scale(self) -> f32 {
        match self {
            Grade::Crude => 0.7,
            Grade::Mundane => 1.0,
            Grade::Fine => 1.25,
            Grade::Superior => 1.5,
            Grade::Spirit => 1.9,
            Grade::Divine => 2.4,
        }
    }

    /// How many random affixes it rolls.
    fn affixes(self) -> usize {
        match self {
            Grade::Crude | Grade::Mundane => 0,
            Grade::Fine => 1,
            Grade::Superior => 2,
            Grade::Spirit => 3,
            Grade::Divine => 4,
        }
    }

    /// The range its 灵韵 rolls in, if it carries any.
    fn resonance(self) -> Option<(f32, f32)> {
        match self {
            Grade::Spirit => Some((5.0, 15.0)),
            Grade::Divine => Some((12.0, 15.0)),
            _ => None,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Stat {
    Strength,
    Dexterity,
    Vitality,
    Spirit,
    Attack,
    Defense,
    MaxHp,
    MaxBlood,
    /// Percent.
    Crit,
    /// Percent.
    Dodge,
    /// Percent.
    Speed,
    Heal,
    /// Percent.
    Haste,
    /// 灵韵: percent to attack, defense, health, and healing.
    Resonance,
}

impl Stat {
    pub const COUNT: usize = 14;

    const ROLLED: [Stat; 13] = [
        Stat::Strength,
        Stat::Dexterity,
        Stat::Vitality,
        Stat::Spirit,
        Stat::Attack,
        Stat::Defense,
        Stat::MaxHp,
        Stat::MaxBlood,
        Stat::Crit,
        Stat::Dodge,
        Stat::Speed,
        Stat::Heal,
        Stat::Haste,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Stat::Strength => "Strength",
            Stat::Dexterity => "Dexterity",
            Stat::Vitality => "Vitality",
            Stat::Spirit => "Spirit",
            Stat::Attack => "Attack",
            Stat::Defense => "Defense",
            Stat::MaxHp => "Health",
            Stat::MaxBlood => "Blood",
            Stat::Crit => "% Crit",
            Stat::Dodge => "% Dodge",
            Stat::Speed => "% Speed",
            Stat::Heal => "Healing",
            Stat::Haste => "% Haste",
            Stat::Resonance => "% Resonance 灵韵",
        }
    }

    /// The most one affix of this stat can hold at `level`.
    pub fn cap(self, level: u8) -> i16 {
        let l = i16::from(level.max(1));
        match self {
            Stat::Strength | Stat::Dexterity | Stat::Vitality | Stat::Spirit => 3 + l,
            Stat::Attack | Stat::Defense | Stat::Heal => 6 + 2 * l,
            Stat::MaxHp | Stat::MaxBlood => 12 + 6 * l,
            Stat::Crit | Stat::Dodge | Stat::Haste => 8,
            Stat::Speed => 10,
            Stat::Resonance => 15,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Affix {
    pub stat: Stat,
    pub value: i16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub base: Base,
    pub grade: Grade,
    /// Item level: scales the base's own stats and caps its affixes.
    pub level: u8,
    pub affixes: Vec<Affix>,
    /// Enhancement at a mechanic's anvil, 0 to `MAX_PLUS`. Weapons only.
    #[serde(default)]
    pub plus: u8,
}

/// Where a hero keeps an item: a backpack index, or a worn slot.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemAt {
    Pack(u8),
    Worn(Slot),
}

/// What raising a weapon to `+next` takes. Past +5 it needs the rare ores.
fn enhance_cost(next: u8) -> Option<Cost> {
    use Material::{BlackIron, CloudIron, ColdCopper, DarkCrystal, PigIron};
    let (materials, gold): (&[(Material, u16)], u32) = match next {
        1 => (&[(PigIron, 3)], 50),
        2 => (&[(PigIron, 4)], 100),
        3 => (&[(CloudIron, 4)], 200),
        4 => (&[(CloudIron, 5)], 350),
        5 => (&[(CloudIron, 6), (ColdCopper, 2)], 550),
        6 => (&[(BlackIron, 4)], 800),
        7 => (&[(BlackIron, 5)], 1200),
        8 => (&[(BlackIron, 6), (DarkCrystal, 2)], 1800),
        9 => (&[(BlackIron, 7), (DarkCrystal, 4)], 2700),
        10 => (&[(BlackIron, 8), (DarkCrystal, 6)], 4000),
        _ => return None,
    };
    Some(Cost::new(materials.iter().copied(), gold))
}

impl Item {
    pub fn plain(base: Base, level: u8) -> Item {
        Item {
            base,
            grade: Grade::Mundane,
            level: level.max(1),
            affixes: Vec::new(),
            plus: 0,
        }
    }

    /// What its next enhancement takes, or none when it is not a weapon or
    /// is already at `MAX_PLUS`.
    pub fn enhancement(&self) -> Option<Cost> {
        if !self.base.is_weapon() {
            return None;
        }
        enhance_cost(self.plus + 1)
    }

    /// How mighty it looks in hand: 0 for most, up to `MAX_GLOW` for a
    /// divine weapon at +10.
    pub fn glow(&self) -> u8 {
        let grade = match self.grade {
            Grade::Divine => 5,
            Grade::Spirit => 2,
            _ => 0,
        };
        (grade + self.plus / 2).min(MAX_GLOW)
    }

    /// Its base stats at its level and grade, then its affixes.
    pub fn stats(&self) -> Vec<Affix> {
        let l = 1.0 + 0.15 * f32::from(self.level.saturating_sub(1));
        let mut out: Vec<Affix> = self
            .base
            .implicit()
            .iter()
            .map(|&(stat, v)| {
                let scaled = match stat {
                    Stat::Speed | Stat::Crit | Stat::Dodge | Stat::Haste => f32::from(v),
                    _ => {
                        let made = f32::from(v) * l * self.grade.scale();
                        let plus = f32::from(self.plus);
                        made + (made * PER_PLUS * plus).max(plus)
                    }
                };
                Affix {
                    stat,
                    value: scaled.round() as i16,
                }
            })
            .collect();
        out.extend(self.affixes.iter().copied());
        out
    }

    /// Gold a merchant pays for it.
    pub fn value(&self) -> u32 {
        let g = 1 + self.grade as u32;
        5 * g * g * u32::from(self.level.max(1))
    }

    pub fn name(&self) -> String {
        let plus = if self.plus > 0 { format!("+{} ", self.plus) } else { String::new() };
        format!("{plus}{} {}", self.grade.name(), self.base.name())
    }

    /// Whether a hero of `level` can put it on: none above its own level.
    pub fn wearable_at(&self, level: u8) -> bool {
        self.level <= level
    }

    /// Whether a saved or sent item could have come from this game.
    pub fn plausible(&self) -> bool {
        self.level >= 1
            && self.plus <= MAX_PLUS
            && (self.plus == 0 || self.base.is_weapon())
            && self.affixes.len() <= MAX_AFFIXES
            && self.affixes.iter().all(|a| {
                let cap = a.stat.cap(self.level);
                a.value >= -cap && a.value <= cap
            })
            && self
                .affixes
                .iter()
                .filter(|a| a.stat == Stat::Resonance)
                .count()
                <= usize::from(self.grade.resonance().is_some())
    }

    /// A random item of `level` and `grade`.
    pub(crate) fn roll(rng: &mut Rng, base: Base, level: u8, grade: Grade) -> Item {
        let mut affixes = Vec::new();
        for _ in 0..grade.affixes() {
            let stat = Stat::ROLLED[rng.below(Stat::ROLLED.len())];
            let cap = stat.cap(level);
            let value = (f32::from(cap) * rng.range(0.4, 1.0)).round().max(1.0) as i16;
            affixes.push(Affix { stat, value });
        }
        if let Some((lo, hi)) = grade.resonance() {
            affixes.push(Affix {
                stat: Stat::Resonance,
                value: rng.range(lo, hi).round() as i16,
            });
        }
        Item {
            base,
            grade,
            level: level.max(1),
            affixes,
            plus: 0,
        }
    }
}

/// What a hero wears, by slot.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Equipment(BTreeMap<Slot, Item>);

impl Equipment {
    pub fn get(&self, s: Slot) -> Option<&Item> {
        self.0.get(&s)
    }

    pub fn get_mut(&mut self, s: Slot) -> Option<&mut Item> {
        self.0.get_mut(&s)
    }

    pub fn put(&mut self, s: Slot, item: Item) -> Option<Item> {
        self.0.insert(s, item)
    }

    pub fn take(&mut self, s: Slot) -> Option<Item> {
        self.0.remove(&s)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Slot, &Item)> {
        self.0.iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&Slot, &mut Item)> {
        self.0.iter_mut()
    }

    pub fn weapon_kind(&self) -> Option<Base> {
        self.get(Slot::MainHand).map(|i| i.base)
    }

    /// The main hand's kind and how well it was made.
    pub fn weapon(&self) -> Option<(Base, Grade)> {
        self.get(Slot::MainHand).map(|i| (i.base, i.grade))
    }

    /// The main hand's attack, or a punch.
    pub fn attack(&self) -> Attack {
        self.weapon_kind().map_or(Base::Ring.attack(), Base::attack)
    }

    pub fn shielded(&self) -> bool {
        self.get(Slot::OffHand).is_some_and(|i| i.base == Base::Shield)
    }

    pub fn climbs(&self) -> bool {
        self.get(Slot::Gloves).is_some_and(|i| i.base == Base::ClimbingPicks)
    }

    /// Whether it rolls on wind fire wheels.
    pub fn rolls(&self) -> bool {
        self.get(Slot::Boots).is_some_and(|i| i.base == Base::WindFireWheels)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Potion {
    Health,
    Blood,
    /// Brings a downed hero back, or yourself.
    Revive,
    /// Jumps about three times as high for a while.
    Leap,
}

impl Potion {
    pub const ALL: [Potion; 4] = [Potion::Health, Potion::Blood, Potion::Revive, Potion::Leap];

    pub fn name(self) -> &'static str {
        match self {
            Potion::Health => "Health Potion",
            Potion::Blood => "Blood Potion",
            Potion::Revive => "Phoenix Draught",
            Potion::Leap => "Leap Draught",
        }
    }

    pub fn price(self) -> u32 {
        match self {
            Potion::Health | Potion::Blood => 15,
            Potion::Revive => 60,
            Potion::Leap => 40,
        }
    }
}

/// Forging materials, after 锻刀武者.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Material {
    /// 生铁: common.
    PigIron,
    /// 云纹铁: hard, adds attack.
    CloudIron,
    /// 玄铁: heavy, adds much attack.
    BlackIron,
    /// 寒铜: tough, adds defense.
    ColdCopper,
    /// 赤铜: adds strength.
    RedCopper,
    /// 玄晶: adds spirit.
    DarkCrystal,
    Hide,
    Bone,
    Wood,
}

impl Material {
    pub const ALL: [Material; 9] = [
        Material::PigIron,
        Material::CloudIron,
        Material::BlackIron,
        Material::ColdCopper,
        Material::RedCopper,
        Material::DarkCrystal,
        Material::Hide,
        Material::Bone,
        Material::Wood,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Material::PigIron => "Pig Iron 生铁",
            Material::CloudIron => "Cloud Iron 云纹铁",
            Material::BlackIron => "Black Iron 玄铁",
            Material::ColdCopper => "Cold Copper 寒铜",
            Material::RedCopper => "Red Copper 赤铜",
            Material::DarkCrystal => "Dark Crystal 玄晶",
            Material::Hide => "Hide 兽皮",
            Material::Bone => "Bone 兽骨",
            Material::Wood => "Wood 木",
        }
    }

    /// The affix the material lends a forged item, and how much per level.
    pub fn lends(self) -> Option<(Stat, i16)> {
        match self {
            Material::PigIron | Material::Wood => None,
            Material::CloudIron => Some((Stat::Attack, 2)),
            Material::BlackIron => Some((Stat::Attack, 3)),
            Material::ColdCopper => Some((Stat::Defense, 2)),
            Material::RedCopper => Some((Stat::Strength, 1)),
            Material::DarkCrystal => Some((Stat::Spirit, 1)),
            Material::Hide => Some((Stat::Dodge, 1)),
            Material::Bone => Some((Stat::MaxHp, 5)),
        }
    }

    /// How much a forge using it can lift the grade.
    pub fn quality(self) -> f32 {
        match self {
            Material::PigIron | Material::Wood | Material::Hide | Material::Bone => 0.0,
            Material::CloudIron | Material::ColdCopper | Material::RedCopper => 0.08,
            Material::BlackIron | Material::DarkCrystal => 0.15,
        }
    }
}

/// Everything a hero carries besides what it wears.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pack {
    pub items: Vec<Item>,
    pub potions: BTreeMap<Potion, u16>,
    pub materials: BTreeMap<Material, u16>,
    pub gold: u32,
}

impl Default for Pack {
    fn default() -> Pack {
        Pack {
            items: Vec::new(),
            potions: [(Potion::Health, 3), (Potion::Blood, 2), (Potion::Revive, 1)]
                .into_iter()
                .collect(),
            materials: BTreeMap::new(),
            gold: 60,
        }
    }
}

impl Pack {
    pub fn potions(&self, p: Potion) -> u16 {
        self.potions.get(&p).copied().unwrap_or(0)
    }

    pub fn material(&self, m: Material) -> u16 {
        self.materials.get(&m).copied().unwrap_or(0)
    }

    /// Adds `n` of `p`, up to the cap. False if none fit.
    pub fn add_potion(&mut self, p: Potion, n: u16) -> bool {
        let have = self.potions(p);
        if have >= MAX_POTIONS {
            return false;
        }
        self.potions.insert(p, have.saturating_add(n).min(MAX_POTIONS));
        true
    }

    pub fn take_potion(&mut self, p: Potion) -> bool {
        let have = self.potions(p);
        if have == 0 {
            return false;
        }
        self.potions.insert(p, have - 1);
        true
    }

    pub fn add_material(&mut self, m: Material, n: u16) {
        let have = self.material(m);
        self.materials
            .insert(m, have.saturating_add(n).min(MAX_MATERIAL));
    }

    pub fn take_material(&mut self, m: Material, n: u16) -> bool {
        let have = self.material(m);
        if have < n {
            return false;
        }
        self.materials.insert(m, have - n);
        true
    }

    pub fn add_gold(&mut self, n: u32) {
        self.gold = self.gold.saturating_add(n).min(MAX_GOLD);
    }

    /// The level of the best flying robe it holds: the one that opens.
    pub fn robe(&self) -> Option<u8> {
        self.items.iter().filter(|i| i.base == Base::FlyingRobe).map(|i| i.level).max()
    }

    pub fn affords(&self, cost: &Cost) -> bool {
        self.gold >= cost.gold && cost.short(self).is_none()
    }

    /// Takes `cost` whole, or nothing when it falls short.
    pub fn pay(&mut self, cost: &Cost) -> bool {
        if !self.affords(cost) {
            return false;
        }
        self.gold -= cost.gold;
        for (m, n) in &cost.materials {
            self.take_material(*m, *n);
        }
        true
    }

    /// False when the backpack already holds `slots` items.
    pub fn add_item(&mut self, item: Item, slots: usize) -> bool {
        if self.items.len() >= slots {
            return false;
        }
        self.items.push(item);
        true
    }
}

/// The starting weapon for a class.
pub fn starter(class: Class) -> Equipment {
    let mut gear = Equipment::default();
    let weapon = match class {
        Class::Fighter => Base::Sword,
        Class::Healer => Base::Staff,
        Class::Archer => Base::Bow,
        Class::Mechanic => Base::Wrench,
    };
    gear.put(Slot::MainHand, Item::plain(weapon, 1));
    if class == Class::Fighter {
        gear.put(Slot::OffHand, Item::plain(Base::Shield, 1));
    }
    gear.put(Slot::Body, Item::plain(Base::Leather, 1));
    gear
}

/// The result of forging `base` from `material` at `level`. `skill` in
/// [0, 1] is how well the heat, hammer, and quench went with the smith's
/// dexterity and spirit blended in.
///
/// Divine needs `q` of 1.05, out of a best 0.75 + 0.15 + 0.2: so only the
/// top materials reach it, and only with `skill` above 0.93.
pub(crate) fn forge(rng: &mut Rng, base: Base, material: Material, level: u8, skill: f32) -> Item {
    let q = skill.clamp(0.0, 1.0) * 0.75 + material.quality() + rng.range(0.0, 0.2);
    let grade = match q {
        q if q >= 1.05 => Grade::Divine,
        q if q >= 0.92 => Grade::Spirit,
        q if q >= 0.75 => Grade::Superior,
        q if q >= 0.5 => Grade::Fine,
        q if q >= 0.25 => Grade::Mundane,
        _ => Grade::Crude,
    };
    let mut item = Item::roll(rng, base, level, grade);
    if let Some((stat, per)) = material.lends()
        && item.affixes.len() < MAX_AFFIXES
    {
        let value = (per * i16::from(level.max(1)).min(10)).min(stat.cap(level));
        item.affixes.push(Affix { stat, value });
    }
    item
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolled_and_forged_items_are_plausible() {
        let mut rng = Rng::new(3);
        for i in 0..500 {
            let base = Base::ALL[i % Base::ALL.len()];
            let grade = Grade::ALL[i % Grade::ALL.len()];
            let level = (i % 40) as u8 + 1;
            assert!(Item::roll(&mut rng, base, level, grade).plausible());
            let m = Material::ALL[i % Material::ALL.len()];
            assert!(forge(&mut rng, base, m, level, (i % 11) as f32 / 10.0).plausible());
        }
    }

    #[test]
    fn a_perfect_forge_with_black_iron_beats_a_botched_one_with_pig_iron() {
        let mut rng = Rng::new(9);
        let mut good = 0;
        let mut bad = 0;
        for _ in 0..200 {
            good += forge(&mut rng, Base::Blade, Material::BlackIron, 5, 1.0).grade as u32;
            bad += forge(&mut rng, Base::Blade, Material::PigIron, 5, 0.0).grade as u32;
        }
        assert!(good > bad * 2, "{good} vs {bad}");
    }

    fn divine_share(material: Material, skill: f32) -> f32 {
        let mut rng = Rng::new(21);
        let n = 4000;
        let divine = (0..n)
            .map(|_| forge(&mut rng, Base::Railgun, material, 30, skill))
            .inspect(|i| assert!(i.plausible(), "{i:?}"))
            .filter(|i| i.grade == Grade::Divine)
            .count();
        divine as f32 / n as f32
    }

    #[test]
    fn divine_comes_only_from_near_perfect_work_with_the_top_materials() {
        assert_eq!(divine_share(Material::BlackIron, 0.9), 0.0, "sloppy work");
        assert_eq!(divine_share(Material::CloudIron, 1.0), 0.0, "lesser material");
        let perfect = divine_share(Material::DarkCrystal, 1.0);
        assert!((0.18..0.32).contains(&perfect), "{perfect}");
    }

    #[test]
    fn a_divine_item_rolls_four_affixes_and_resonance() {
        let item = Item::roll(&mut Rng::new(5), Base::Railgun, 30, Grade::Divine);
        assert_eq!(item.affixes.len(), 5);
        assert_eq!(item.affixes.iter().filter(|a| a.stat == Stat::Resonance).count(), 1);
        let spirit = Item::roll(&mut Rng::new(5), Base::Railgun, 30, Grade::Spirit);
        assert!(item.stats()[0].value > spirit.stats()[0].value);
    }

    #[test]
    fn enhanced_weapons_stay_plausible_up_to_the_cap_and_no_further() {
        let mut rng = Rng::new(4);
        for (i, base) in Base::WEAPONS.into_iter().filter(|b| b.is_weapon()).enumerate() {
            let m = Material::ALL[i % Material::ALL.len()];
            let mut item = forge(&mut rng, base, m, 40, 1.0);
            while item.enhancement().is_some() {
                item.plus += 1;
                assert!(item.plausible(), "{item:?}");
            }
            assert_eq!(item.plus, MAX_PLUS, "{base:?}");
            item.plus += 1;
            assert!(!item.plausible());
        }
        let mut ring = Item::plain(Base::Ring, 1);
        assert_eq!(ring.enhancement(), None);
        ring.plus = 1;
        assert!(!ring.plausible(), "only weapons take enhancement");
    }

    #[test]
    fn an_enhanced_name_leads_with_its_plus() {
        let mut item = Item::plain(Base::Railgun, 30);
        item.grade = Grade::Spirit;
        item.plus = 7;
        assert_eq!(item.name(), "+7 Spirit 灵品 Railgun");
    }

    #[test]
    fn an_inflated_affix_is_implausible() {
        let mut item = Item::plain(Base::Ring, 1);
        item.affixes.push(Affix {
            stat: Stat::Attack,
            value: 999,
        });
        assert!(!item.plausible());
    }
}
