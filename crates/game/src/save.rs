//! What a browser keeps between visits: its hero, the companions it
//! recruited, and how far its world got. The room hands these out and
//! takes them back in a hello, where it treats them as hostile: a save
//! that could not have come from play is cut back to one that could.

use serde::{Deserialize, Serialize};

use crate::item::{BACKPACK, Equipment, MAX_GOLD, MAX_MATERIAL, MAX_POTIONS, Pack, Slot};
use crate::stats::{Attributes, Class, MAX_LEVEL, attribute_budget, xp_to_next};
use crate::world::MAX_TOWNS;

pub const MAX_COMPANIONS: usize = 5;
pub const MAX_NAME: usize = 24;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Companion {
    /// By `world::hero_name`.
    pub name: u16,
    pub class: Class,
    pub female: bool,
    pub level: u8,
    pub gear: Equipment,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterSave {
    pub class: Class,
    pub female: bool,
    pub level: u8,
    pub xp: u32,
    /// Attributes before gear, with spent points.
    pub base: Attributes,
    pub points: u16,
    pub gear: Equipment,
    pub pack: Pack,
    pub companions: Vec<Companion>,
    /// The town it last saved at, where it wakes in any room.
    pub town: u16,
    /// The furthest town it has reached in any room. Its gates open for it
    /// in every room.
    #[serde(default)]
    pub furthest: u16,
    /// Legs whose errand it has done, bit `n` for the road into town `n`.
    #[serde(default)]
    pub errands: u64,
}

impl CharacterSave {
    pub fn new(class: Class, female: bool) -> CharacterSave {
        CharacterSave {
            class,
            female,
            level: 1,
            xp: 0,
            base: class.base(),
            points: 0,
            gear: crate::item::starter(class),
            pack: Pack::default(),
            companions: Vec::new(),
            town: 0,
            furthest: 0,
            errands: 0,
        }
    }

    /// The save as it could have come from play. `None` when it is too far
    /// gone to keep: the caller starts a new hero.
    pub fn sanitized(mut self) -> Option<CharacterSave> {
        self.level = self.level.clamp(1, MAX_LEVEL);
        self.xp = self.xp.min(xp_to_next(self.level));
        let budget = attribute_budget(self.class, self.level);
        let spent = self.base.sum() + u32::from(self.points);
        let floor = self.class.base();
        let below = Attributes::new(
            self.base.str.min(floor.str),
            self.base.dex.min(floor.dex),
            self.base.vit.min(floor.vit),
            self.base.spi.min(floor.spi),
        ) != floor;
        if spent > budget || below {
            return None;
        }
        let class = self.class;
        let level = self.level;
        let gear_ok = |gear: &Equipment, class: Class, level: u8| {
            gear.iter().all(|(slot, item)| {
                let fits = item.base.slot() == Some(*slot)
                    || (*slot == Slot::Ring2 && item.base.slot() == Some(Slot::Ring1));
                fits && item.base.usable_by(class)
                    && item.plausible()
                    && item.level <= level.saturating_add(5)
            })
        };
        if !gear_ok(&self.gear, class, level) {
            return None;
        }
        self.companions.truncate(MAX_COMPANIONS);
        self.companions.retain(|c| {
            c.level >= 1
                && c.level <= level.saturating_add(2).min(MAX_LEVEL)
                && gear_ok(&c.gear, c.class, c.level)
        });
        self.pack.items.retain(|i| i.plausible() && i.level <= level.saturating_add(5));
        self.pack.items.truncate(BACKPACK * (1 + self.companions.len()));
        for n in self.pack.potions.values_mut() {
            *n = (*n).min(MAX_POTIONS);
        }
        for n in self.pack.materials.values_mut() {
            *n = (*n).min(MAX_MATERIAL);
        }
        self.pack.gold = self.pack.gold.min(MAX_GOLD);
        self.town = self.town.min(MAX_TOWNS as u16 - 1);
        self.furthest = self.furthest.clamp(self.town, MAX_TOWNS as u16 - 1);
        Some(self)
    }
}

/// How far a room's world got, kept by its host's browser.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldSave {
    pub seed: u64,
    /// The furthest town whose guardian has fallen.
    pub reached: u16,
}

/// A player's name with control characters gone, trimmed, at most
/// `MAX_NAME` characters, and never empty.
pub fn clean_name(raw: &str) -> String {
    let s: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    let s = s.trim();
    if s.is_empty() {
        "Wanderer".into()
    } else {
        s.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::{Affix, Base, Item, Stat};

    #[test]
    fn a_save_from_before_furthest_reached_its_own_town() {
        let mut old = serde_json::to_value(CharacterSave::new(Class::Archer, true)).expect("json");
        let o = old.as_object_mut().expect("object");
        o.remove("furthest");
        o.insert("world".into(), 77.into());
        o.insert("town".into(), 4.into());
        let s: CharacterSave = serde_json::from_value(old).expect("an old save loads");
        assert_eq!(s.sanitized().map(|s| (s.town, s.furthest)), Some((4, 4)));
    }

    #[test]
    fn a_save_from_before_errands_loads_with_none_done() {
        let mut old = serde_json::to_value(CharacterSave::new(Class::Healer, true)).expect("json");
        old.as_object_mut().expect("object").remove("errands");
        let s: CharacterSave = serde_json::from_value(old).expect("an old save loads");
        assert_eq!(s.errands, 0);
    }

    #[test]
    fn a_save_keeps_a_backpack_share_for_each_companion() {
        let mut s = CharacterSave::new(Class::Fighter, false);
        s.pack.items = vec![Item::plain(Base::Cap, 1); 3 * BACKPACK];
        assert_eq!(s.clone().sanitized().map(|s| s.pack.items.len()), Some(BACKPACK));
        s.companions.push(Companion {
            name: 0,
            class: Class::Archer,
            female: false,
            level: 1,
            gear: Equipment::default(),
        });
        assert_eq!(s.sanitized().map(|s| s.pack.items.len()), Some(2 * BACKPACK));
    }

    #[test]
    fn a_new_save_survives_sanitizing_unchanged() {
        for class in Class::ALL {
            let s = CharacterSave::new(class, false);
            assert_eq!(s.clone().sanitized(), Some(s));
        }
    }

    #[test]
    fn inflated_attributes_or_gear_are_refused_and_piles_are_capped() {
        let mut s = CharacterSave::new(Class::Fighter, false);
        s.base.str += 50;
        assert_eq!(s.sanitized(), None);

        let mut s = CharacterSave::new(Class::Fighter, false);
        let mut sword = Item::plain(Base::Sword, 1);
        sword.affixes.push(Affix {
            stat: Stat::Attack,
            value: 5000,
        });
        s.gear.put(Slot::MainHand, sword);
        assert_eq!(s.sanitized(), None);

        let mut s = CharacterSave::new(Class::Healer, true);
        s.gear.put(Slot::MainHand, Item::plain(Base::MachineGun, 1));
        assert_eq!(s.sanitized(), None, "a healer cannot wield a machine gun");

        let mut s = CharacterSave::new(Class::Archer, false);
        s.pack.gold = u32::MAX;
        s.pack.potions.insert(crate::item::Potion::Revive, 9999);
        s.level = 200;
        let s = s.sanitized().expect("kept");
        assert_eq!(s.level, MAX_LEVEL);
        assert_eq!(s.pack.gold, MAX_GOLD);
        assert_eq!(s.pack.potions(crate::item::Potion::Revive), MAX_POTIONS);
    }

    #[test]
    fn a_save_from_before_enhancement_loads_with_every_item_at_plus_zero() {
        let mut s = CharacterSave::new(Class::Mechanic, false);
        s.pack.items.push(Item::plain(Base::ArcGun, 3));
        let mut json = serde_json::to_value(&s).expect("to json");
        fn strip(v: &mut serde_json::Value) -> usize {
            match v {
                serde_json::Value::Object(o) => {
                    usize::from(o.remove("plus").is_some()) + o.values_mut().map(strip).sum::<usize>()
                }
                serde_json::Value::Array(a) => a.iter_mut().map(strip).sum(),
                _ => 0,
            }
        }
        assert_eq!(strip(&mut json), 3, "wrench, leather, arc gun");
        let old: CharacterSave = serde_json::from_value(json).expect("an old save loads");
        assert_eq!(old, s);
        assert_eq!(old.sanitized(), Some(s));
    }

    #[test]
    fn names_are_cleaned() {
        assert_eq!(clean_name("  \u{7}Ann\n "), "Ann");
        assert_eq!(clean_name(""), "Wanderer");
        assert_eq!(clean_name(&"x".repeat(100)).chars().count(), MAX_NAME);
    }
}
