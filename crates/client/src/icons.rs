//! A small engraved icon set: SVG path data on a 24×24 grid, drawn as
//! strokes, for skills, potions, classes, gear, and the menu.

use game::item::{Base, Potion, Slot};
use game::stats::{Class, Skill};

pub fn skill(s: Skill) -> &'static str {
    match s {
        // A blade sweeping round.
        Skill::Cleave => "M4 16a9 9 0 0 1 16 0M12 4v9M10 6l2-2 2 2M9 13h6",
        Skill::ShieldWall => "M12 3l7 3v6c0 4-3 7-7 9-4-2-7-5-7-9V6zM12 7v10M8 11h8",
        Skill::Charge => "M3 12h11M10 7l5 5-5 5M17 6l4 6-4 6",
        Skill::Mend => "M12 20s-7-4.5-7-10a4 4 0 0 1 7-2.5A4 4 0 0 1 19 10c0 5.5-7 10-7 10zM12 9v6M9 12h6",
        Skill::Sanctuary => "M12 3v4M12 17v4M3 12h4M17 12h4M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8z",
        Skill::Revive => "M12 21V9M8 13l4-4 4 4M6 5h12",
        Skill::AimedShot => "M12 3v4M12 17v4M3 12h4M17 12h4M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6z",
        Skill::Volley => "M4 20L18 6M8 20L20 8M4 16L16 4M14 4h4v4",
        Skill::RapidFire => "M3 8h10M3 12h14M3 16h10M15 6l4 6-4 6",
        Skill::Turret => "M6 21h12M9 21v-6h6v6M12 15V9M8 9h10l-2-3H10z",
        Skill::Bomb => "M11 21a7 7 0 1 0 0-14 7 7 0 0 0 0 14zM14 8l3-3M18 3l1 1M20 6h1",
        Skill::Repair => "M14 4a4 4 0 0 0-4 5L4 15l3 3 6-6a4 4 0 0 0 5-4l-2 2-2-1-1-2z",
    }
}

pub fn potion(_: Potion) -> &'static str {
    "M10 3h4M10 3v5L6 15a4 4 0 0 0 3.5 6h5A4 4 0 0 0 18 15l-4-7V3M7.5 14h9"
}

pub fn class(c: Class) -> &'static str {
    match c {
        Class::Fighter => "M5 19L17 7M14 4h6v6M7 15l2 2M19 19L9 9M4 5a5 5 0 0 0 5 5l1-1-5-5z",
        Class::Healer => "M12 20c-5-2-8-6-8-10 3 0 6 2 8 5 2-3 5-5 8-5 0 4-3 8-8 10zM12 15V4M9 7l3-3 3 3",
        Class::Archer => "M6 3c8 2 13 7 15 15M6 3l15 15M3 21l14-14M14 7h3v3",
        Class::Mechanic => "M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM12 2v3M12 19v3M2 12h3M19 12h3M5 5l2 2M17 17l2 2M5 19l2-2M17 7l2-2",
    }
}

pub fn slot(s: Slot) -> &'static str {
    match s {
        Slot::MainHand => base(Base::Sword),
        Slot::OffHand => base(Base::Shield),
        Slot::Head => base(Base::Helm),
        Slot::Body => base(Base::Leather),
        Slot::Gloves => base(Base::Gloves),
        Slot::Boots => base(Base::Boots),
        Slot::Ring1 | Slot::Ring2 => base(Base::Ring),
        Slot::Amulet => base(Base::Amulet),
    }
}

pub fn base(b: Base) -> &'static str {
    match b {
        Base::Sword => "M19 3l-9 9M19 3h-3M19 3v3M8 14l2 2M6 12l6 6M5 19l3-3",
        Base::Blade => "M20 4c-4 2-9 7-11 11l2 2c4-2 9-7 9-13zM6 14l4 4M4 20l3-3",
        Base::Axe => "M6 20L17 6M13 4c4 0 7 3 7 7l-5-2z",
        Base::Shield => "M12 3l7 3v6c0 4-3 7-7 9-4-2-7-5-7-9V6z",
        Base::Staff => "M6 21L17 8M17 8a3 3 0 1 0 0-4 3 3 0 0 0 0 4z",
        Base::Bow => "M7 3c7 2 12 7 14 14M7 3l14 14M4 20l9-9",
        Base::Gun => "M3 9h15v4H9l-1 5H5l1-5H3zM18 10h3",
        Base::MachineGun => "M2 9h17v4H9l-1 5H5l1-5H2zM19 10h3M12 13v4h3",
        Base::Wrench => "M14 4a4 4 0 0 0-4 5L4 15l3 3 6-6a4 4 0 0 0 5-4l-2 2-2-1-1-2z",
        Base::FlameThrower => "M3 12h10v3H3zM13 13h3M18 9c2 1 3 3 2 5-1 1-3 1-3-1 0-1 1-2 1-4z",
        Base::ArcGun => "M3 12h10v3H3zM15 8l2 3-2 1 3 4M20 7l-2 4",
        Base::Railgun => "M2 12h8v3H2zM10 11h12M10 16h12M12 13.5h9",
        Base::RocketLauncher => "M3 10h14v5H3zM17 9l4 3.5-4 3.5M7 15l-1 4h3l1-4",
        Base::Cap => "M4 15a8 8 0 0 1 16 0zM2 15h20",
        Base::Helm => "M5 14a7 7 0 0 1 14 0v5H5zM12 7V3M9 14v5M15 14v5",
        Base::Robe => "M9 3h6l4 18H5zM12 3v18M7 8h10",
        Base::Leather | Base::Plate => "M8 3h8l3 4-2 2v12H7V9L5 7zM9 12h6M9 16h6",
        Base::Gloves | Base::Gauntlets => "M7 21v-9l-2-3 2-1 2 2V4h2v6V3h2v7V4h2v7l2-2 1 1-3 6v5z",
        Base::Boots | Base::Greaves => "M8 3h5v11l6 3v4H6v-8z",
        Base::Ring => "M12 9a6 6 0 1 0 0 12 6 6 0 0 0 0-12zM10 4h4l1 3H9z",
        Base::Amulet => "M5 3c0 6 3 9 7 9s7-3 7-9M12 12l-3 4 3 5 3-5z",
        Base::ClimbingPicks => "M5 21L13 6M13 6l4-3 2 3-5 1M11 21L19 9M19 9l2 2",
        Base::WindFireWheels => "M12 7a6 6 0 1 0 0 12 6 6 0 0 0 0-12zM12 13v.01M12 7v12M6 13h12M7 6c0-2 2-3 2-5 1 2 3 2 3 5M15 7c1-1 1-3 3-4 0 2 2 3 1 5",
        Base::FlyingRobe => "M12 4l-3 2-7 13 6-2 4 4 4-4 6 2-7-13zM12 4v17",
    }
}

pub const BAG: &str = "M6 8h12l1 13H5zM9 8V6a3 3 0 0 1 6 0v2";
pub const PARTY: &str = "M9 11a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM3 20c0-4 3-6 6-6s6 2 6 6M16 11a3 3 0 1 0 0-6M17 14c2 1 4 3 4 6";
pub const HELP: &str = "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM9.5 9a2.5 2.5 0 1 1 3.5 2.3c-.6.3-1 .9-1 1.7M12 17h.01";
pub const SOUND: &str = "M4 9h4l5-4v14l-5-4H4zM16 9a4 4 0 0 1 0 6M18.5 6.5a8 8 0 0 1 0 11";
pub const GOLD: &str = "M12 20a8 8 0 1 0 0-16 8 8 0 0 0 0 16zM12 8v8M10 10h3a1 1 0 0 1 0 2h-2a1 1 0 0 0 0 2h3";

#[cfg(test)]
mod tests {
    use super::*;

    /// Every path starts with a move and uses only plain SVG path letters.
    fn well_formed(d: &str) -> bool {
        d.starts_with('M') && d.chars().all(|c| "MLHVCSQTAZmlhvcsqtaz0123456789.- ,".contains(c))
    }

    #[test]
    fn every_icon_is_a_plain_path() {
        for c in Class::ALL {
            assert!(well_formed(class(c)), "{c:?}");
            for s in c.skills() {
                assert!(well_formed(skill(s)), "{s:?}");
            }
        }
        for b in Base::ALL {
            assert!(well_formed(base(b)), "{b:?}");
        }
        for s in Slot::ALL {
            assert!(well_formed(slot(s)), "{s:?}");
        }
        for d in [BAG, PARTY, HELP, SOUND, GOLD, potion(Potion::Health)] {
            assert!(well_formed(d));
        }
    }
}
