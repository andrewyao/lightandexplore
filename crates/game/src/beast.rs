//! The animals that roam the wild, and the one table of their numbers.

use serde::{Deserialize, Serialize};

use crate::physics::Gait;

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Species {
    Wolf,
    Fox,
    Stag,
    Deer,
    /// A pack leader, bigger and meaner than a wolf.
    DireWolf,
    /// Guards the road into a town. Slay it to open the gate.
    Guardian,
}

/// One species' numbers at level 1.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Spec {
    pub hp: u32,
    pub attack: u32,
    pub defense: u32,
    /// Metres per second.
    pub speed: f32,
    /// Notices a hero this close.
    pub aggro: f32,
    /// Bites from this close.
    pub reach: f32,
    /// Seconds between bites.
    pub every: f32,
    pub xp: u32,
    /// Runs from heroes instead of fighting.
    pub timid: bool,
    /// Body radius.
    pub radius: f32,
    /// From hooves to the top of the back or head.
    pub height: f32,
    pub gait: Gait,
}

impl Species {
    pub fn spec(self) -> Spec {
        match self {
            Species::Wolf => Spec {
                hp: 34,
                attack: 7,
                defense: 2,
                speed: 5.4,
                aggro: 15.0,
                reach: 1.7,
                every: 1.1,
                xp: 12,
                timid: false,
                height: 1.1,
                gait: Gait::Walk,
                radius: 0.5,
            },
            Species::Fox => Spec {
                hp: 20,
                attack: 5,
                defense: 1,
                speed: 6.2,
                aggro: 10.0,
                reach: 1.4,
                every: 0.8,
                xp: 7,
                timid: false,
                height: 0.8,
                gait: Gait::Walk,
                radius: 0.35,
            },
            Species::Stag => Spec {
                hp: 70,
                attack: 11,
                defense: 5,
                speed: 5.6,
                aggro: 8.0,
                reach: 2.0,
                every: 1.6,
                xp: 20,
                timid: false,
                height: 2.0,
                gait: Gait::Walk,
                radius: 0.7,
            },
            Species::Deer => Spec {
                hp: 26,
                attack: 2,
                defense: 1,
                speed: 6.5,
                aggro: 9.0,
                reach: 1.5,
                every: 1.5,
                xp: 5,
                timid: true,
                height: 1.6,
                gait: Gait::Walk,
                radius: 0.6,
            },
            Species::DireWolf => Spec {
                hp: 90,
                attack: 12,
                defense: 5,
                speed: 5.6,
                aggro: 18.0,
                reach: 2.0,
                every: 1.0,
                xp: 40,
                timid: false,
                height: 1.3,
                gait: Gait::Walk,
                radius: 0.6,
            },
            Species::Guardian => Spec {
                hp: 320,
                attack: 16,
                defense: 9,
                speed: 5.2,
                aggro: 16.0,
                reach: 2.6,
                every: 1.3,
                xp: 150,
                timid: false,
                height: 2.5,
                gait: Gait::Walk,
                radius: 0.9,
            },
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Species::Wolf => "Wolf 狼",
            Species::Fox => "Fox 狐",
            Species::Stag => "Stag 雄鹿",
            Species::Deer => "Deer 鹿",
            Species::DireWolf => "Dire Wolf 恶狼",
            Species::Guardian => "Guardian 守关兽",
        }
    }

    /// Strength multiplier at `level`.
    pub fn scale(level: u8) -> f32 {
        1.0 + 0.28 * f32::from(level.saturating_sub(1))
    }
}
