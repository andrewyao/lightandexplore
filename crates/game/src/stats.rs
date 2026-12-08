//! Classes, attributes, and the one function that turns a hero's base
//! attributes, level, and gear into the numbers combat reads.

use serde::{Deserialize, Serialize};

use crate::item::{Equipment, Stat};

pub const MAX_LEVEL: u8 = 50;
/// Attribute points a level-up grants to spend.
pub const POINTS_PER_LEVEL: u16 = 5;
/// Metres per second at speed 1.0.
pub const BASE_SPEED: f32 = 5.0;

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Class {
    /// Swords, axes (斧头), and shields (盾). Fights up front and holds the line.
    Fighter,
    /// Restores allies' health and blood (气血), and revives the fallen.
    Healer,
    /// Bows, guns, and machine guns: fights from a distance.
    Archer,
    /// Fights, gathers materials, and forges special weapons.
    Mechanic,
}

impl Class {
    pub const ALL: [Class; 4] = [Class::Fighter, Class::Healer, Class::Archer, Class::Mechanic];

    pub fn name(self) -> &'static str {
        match self {
            Class::Fighter => "Fighter",
            Class::Healer => "Healer",
            Class::Archer => "Archer",
            Class::Mechanic => "Mechanic",
        }
    }

    /// Attributes at level 1.
    pub fn base(self) -> Attributes {
        match self {
            Class::Fighter => Attributes::new(14, 8, 13, 5),
            Class::Healer => Attributes::new(6, 8, 10, 16),
            Class::Archer => Attributes::new(7, 16, 9, 8),
            Class::Mechanic => Attributes::new(11, 11, 10, 8),
        }
    }

    /// What each level adds on its own, besides the points to spend.
    pub fn growth(self) -> Attributes {
        match self {
            Class::Fighter => Attributes::new(2, 1, 2, 0),
            Class::Healer => Attributes::new(0, 1, 1, 3),
            Class::Archer => Attributes::new(1, 3, 1, 0),
            Class::Mechanic => Attributes::new(1, 2, 1, 1),
        }
    }

    /// The three skills on keys 1 to 3.
    pub fn skills(self) -> [Skill; 3] {
        match self {
            Class::Fighter => [Skill::Cleave, Skill::ShieldWall, Skill::Charge],
            Class::Healer => [Skill::Mend, Skill::Sanctuary, Skill::Revive],
            Class::Archer => [Skill::AimedShot, Skill::Volley, Skill::RapidFire],
            Class::Mechanic => [Skill::Turret, Skill::Bomb, Skill::Repair],
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Skill {
    /// Hits everything around you.
    Cleave,
    /// Takes far less damage for a while and draws nearby beasts.
    ShieldWall,
    /// Dashes ahead and strikes the first beast met.
    Charge,
    /// Heals and restores blood to the most hurt ally near you.
    Mend,
    /// Heals every ally around you.
    Sanctuary,
    /// Brings a downed ally back.
    Revive,
    /// One heavy shot that passes through.
    AimedShot,
    /// A fan of five shots.
    Volley,
    /// Attacks twice as fast for a while.
    RapidFire,
    /// Deploys a turret that shoots beasts for a while.
    Turret,
    /// Throws a bomb that bursts ahead.
    Bomb,
    /// Patches up yourself and allies close by.
    Repair,
}

impl Skill {
    pub fn name(self) -> &'static str {
        match self {
            Skill::Cleave => "Cleave",
            Skill::ShieldWall => "Shield Wall",
            Skill::Charge => "Charge",
            Skill::Mend => "Mend",
            Skill::Sanctuary => "Sanctuary",
            Skill::Revive => "Revive",
            Skill::AimedShot => "Aimed Shot",
            Skill::Volley => "Volley",
            Skill::RapidFire => "Rapid Fire",
            Skill::Turret => "Turret",
            Skill::Bomb => "Bomb",
            Skill::Repair => "Repair",
        }
    }

    /// Blood it costs.
    pub fn cost(self) -> u16 {
        match self {
            Skill::Cleave | Skill::AimedShot => 12,
            Skill::ShieldWall | Skill::Mend | Skill::Bomb => 16,
            Skill::Charge | Skill::Volley | Skill::Repair => 18,
            Skill::Sanctuary | Skill::RapidFire => 24,
            Skill::Revive | Skill::Turret => 30,
        }
    }

    /// Seconds before it can be used again.
    pub fn cooldown_secs(self) -> f32 {
        match self {
            Skill::Cleave | Skill::Mend | Skill::AimedShot => 3.0,
            Skill::Bomb => 5.0,
            Skill::Charge | Skill::Volley => 6.0,
            Skill::Repair => 8.0,
            Skill::Sanctuary | Skill::ShieldWall => 12.0,
            Skill::Revive => 15.0,
            Skill::RapidFire | Skill::Turret => 20.0,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Attr {
    Strength,
    Dexterity,
    Vitality,
    Spirit,
}

impl Attr {
    pub const ALL: [Attr; 4] = [Attr::Strength, Attr::Dexterity, Attr::Vitality, Attr::Spirit];

    pub fn name(self) -> &'static str {
        match self {
            Attr::Strength => "Strength",
            Attr::Dexterity => "Dexterity",
            Attr::Vitality => "Vitality",
            Attr::Spirit => "Spirit",
        }
    }
}

/// Strength (力量), Dexterity (敏捷), Vitality (体质), Spirit (精神).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attributes {
    pub str: u16,
    pub dex: u16,
    pub vit: u16,
    pub spi: u16,
}

impl Attributes {
    pub const fn new(str: u16, dex: u16, vit: u16, spi: u16) -> Attributes {
        Attributes { str, dex, vit, spi }
    }

    pub fn get(&self, a: Attr) -> u16 {
        match a {
            Attr::Strength => self.str,
            Attr::Dexterity => self.dex,
            Attr::Vitality => self.vit,
            Attr::Spirit => self.spi,
        }
    }

    pub fn get_mut(&mut self, a: Attr) -> &mut u16 {
        match a {
            Attr::Strength => &mut self.str,
            Attr::Dexterity => &mut self.dex,
            Attr::Vitality => &mut self.vit,
            Attr::Spirit => &mut self.spi,
        }
    }

    pub fn sum(&self) -> u32 {
        u32::from(self.str) + u32::from(self.dex) + u32::from(self.vit) + u32::from(self.spi)
    }

    pub fn plus(self, o: Attributes, times: u16) -> Attributes {
        Attributes {
            str: self.str.saturating_add(o.str.saturating_mul(times)),
            dex: self.dex.saturating_add(o.dex.saturating_mul(times)),
            vit: self.vit.saturating_add(o.vit.saturating_mul(times)),
            spi: self.spi.saturating_add(o.spi.saturating_mul(times)),
        }
    }
}

/// What combat reads. Every number a hero fights with comes from `derive`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Derived {
    /// Attributes with gear added.
    pub attrs: Attributes,
    pub max_hp: u32,
    /// Blood (气血): what skills spend.
    pub max_blood: u32,
    pub attack: u32,
    pub defense: u32,
    /// Percent.
    #[serde(deserialize_with = "crate::geom::finite")]
    pub crit: f32,
    /// Percent.
    #[serde(deserialize_with = "crate::geom::finite")]
    pub dodge: f32,
    pub heal: u32,
    /// 1.0 walks at `BASE_SPEED`.
    #[serde(deserialize_with = "crate::geom::finite")]
    pub speed: f32,
    /// 1.0 swings or shoots at the weapon's own rate.
    #[serde(deserialize_with = "crate::geom::finite")]
    pub haste: f32,
}

/// The XP that takes a hero from `level` to the next.
pub fn xp_to_next(level: u8) -> u32 {
    let l = u32::from(level.max(1));
    40 + 25 * l * l
}

/// All attribute points a hero of `class` at `level` has, spent or not.
pub fn attribute_budget(class: Class, level: u8) -> u32 {
    let gained = u16::from(level.clamp(1, MAX_LEVEL)) - 1;
    class.base().plus(class.growth(), gained).sum() + u32::from(gained * POINTS_PER_LEVEL)
}

pub fn derive(class: Class, level: u8, base: Attributes, gear: &Equipment) -> Derived {
    let mut a = base;
    let mut flat = [0i32; Stat::COUNT];
    for (_, item) in gear.iter() {
        for affix in item.stats() {
            flat[affix.stat as usize] += i32::from(affix.value);
        }
    }
    let add = |v: u16, s: Stat| -> u16 {
        (i32::from(v) + flat[s as usize]).clamp(0, i32::from(u16::MAX)) as u16
    };
    a.str = add(a.str, Stat::Strength);
    a.dex = add(a.dex, Stat::Dexterity);
    a.vit = add(a.vit, Stat::Vitality);
    a.spi = add(a.spi, Stat::Spirit);
    let lvl = u32::from(level.max(1));
    let weapon = gear.weapon_kind();
    let ranged = weapon.is_some_and(|w| w.ranged());
    // Melee hits with strength, ranged with dexterity; the other helps a little.
    let (main, side) = if ranged {
        (a.dex, a.str)
    } else {
        (a.str, a.dex)
    };
    // Each class's passive.
    match class {
        Class::Fighter => {
            flat[Stat::Defense as usize] += 2 + i32::from(level) / 2;
            flat[Stat::MaxHp as usize] += 20;
        }
        Class::Healer => flat[Stat::Heal as usize] += 4 + i32::from(level),
        Class::Archer => flat[Stat::Crit as usize] += 5,
        Class::Mechanic => flat[Stat::Attack as usize] += 2 + i32::from(level) / 2,
    }
    let pos = |s: Stat| flat[s as usize].max(0) as u32;
    let pct = |s: Stat| flat[s as usize] as f32;
    let resonance = 1.0 + pct(Stat::Resonance) / 100.0;
    let attack =
        (2 * u32::from(main) + u32::from(side) / 2 + lvl * 2 + pos(Stat::Attack)) as f32 * resonance;
    let defense = (u32::from(a.vit) / 2 + lvl + pos(Stat::Defense)) as f32 * resonance;
    Derived {
        attrs: a,
        max_hp: ((60 + 9 * u32::from(a.vit) + 6 * lvl + pos(Stat::MaxHp)) as f32 * resonance) as u32,
        max_blood: 40 + 4 * u32::from(a.spi) + 2 * lvl + pos(Stat::MaxBlood),
        attack: attack as u32,
        defense: defense as u32,
        crit: (5.0 + f32::from(a.dex) * 0.25 + pct(Stat::Crit)).clamp(0.0, 60.0),
        dodge: (2.0 + f32::from(a.dex) * 0.15 + pct(Stat::Dodge)).clamp(0.0, 40.0),
        heal: ((10 + 3 * u32::from(a.spi) + lvl + pos(Stat::Heal)) as f32 * resonance) as u32,
        speed: (1.0 + pct(Stat::Speed) / 100.0).clamp(0.6, 1.6),
        haste: (1.0 + f32::from(a.dex) * 0.004 + pct(Stat::Haste) / 100.0).clamp(0.5, 2.5),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::{Affix, Base, Grade, Item, Slot};

    #[test]
    fn a_fresh_fighter_has_the_expected_numbers() {
        let d = derive(Class::Fighter, 1, Class::Fighter.base(), &Equipment::default());
        // The fighter's passive adds 20 health and 2 defense.
        assert_eq!(d.max_hp, 60 + 9 * 13 + 6 + 20);
        assert_eq!(d.max_blood, 40 + 4 * 5 + 2);
        assert_eq!(d.attack, 2 * 14 + 8 / 2 + 2);
        assert_eq!(d.defense, 13 / 2 + 1 + 2);
        assert!((d.crit - 7.0).abs() < 1e-4);
    }

    #[test]
    fn gear_adds_to_attributes_and_a_bow_makes_dexterity_the_main_stat() {
        let mut gear = Equipment::default();
        let ring = Item {
            base: Base::Ring,
            grade: Grade::Fine,
            level: 1,
            affixes: vec![Affix {
                stat: Stat::Dexterity,
                value: 10,
            }],
            plus: 0,
        };
        gear.put(Slot::Ring1, ring);
        let bare = derive(Class::Archer, 1, Class::Archer.base(), &Equipment::default());
        let ringed = derive(Class::Archer, 1, Class::Archer.base(), &gear);
        assert_eq!(ringed.attrs.dex, bare.attrs.dex + 10);
        let mut bowed = gear.clone();
        bowed.put(Slot::MainHand, Item::plain(Base::Bow, 1));
        let shot = derive(Class::Archer, 1, Class::Archer.base(), &bowed);
        assert!(shot.attack > ringed.attack, "dexterity drives a bow");
    }

    #[test]
    fn the_attribute_budget_counts_growth_and_points() {
        assert_eq!(attribute_budget(Class::Healer, 1), Class::Healer.base().sum());
        let two = attribute_budget(Class::Healer, 2);
        assert_eq!(
            two,
            Class::Healer.base().sum() + Class::Healer.growth().sum() + 5
        );
    }
}
