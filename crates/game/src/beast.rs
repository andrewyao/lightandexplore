//! The animals that roam the wild, and the one table of their numbers.

use serde::{Deserialize, Serialize};

use crate::physics::Gait;
use crate::world::Theme;

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Species {
    Wolf,
    Fox,
    Stag,
    Deer,
    /// A pack leader, bigger and meaner than a wolf.
    DireWolf,
    /// Guards the road into a grassland town. Slay it to open the gate.
    Guardian,
    /// Stalks a snow peak's slopes.
    SnowLeopard,
    /// Guards a snow peak's town.
    GreatLeopard,
    /// Waits in a spider cave's webs.
    GiantSpider,
    /// Swarms out of a spider cave's webs.
    Spiderling,
    /// Guards a spider cave's town.
    BroodMother,
    /// Molten rock that walks, and walks through lava.
    LavaGuardian,
    /// Guards a lava cave's town.
    LavaTitan,
    /// A soldier built of ice.
    IceSoldier,
    /// Guards an ice cave's town.
    IceKnight,
    /// Lurks in a river, fast in the water.
    Crocodile,
    /// Guards a river's town.
    GreatCroc,
}

/// A beast's numbers, written once per kind.
#[allow(clippy::too_many_arguments)]
const fn spec(hp: u32, attack: u32, defense: u32, speed: f32, aggro: f32, reach: f32, every: f32, xp: u32, height: f32, radius: f32, gait: Gait) -> Spec {
    Spec {
        hp,
        attack,
        defense,
        speed,
        aggro,
        reach,
        every,
        xp,
        timid: false,
        radius,
        height,
        gait,
    }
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
                hp: 51,
                attack: 11,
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
                hp: 30,
                attack: 8,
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
                hp: 105,
                attack: 18,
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
                hp: 135,
                attack: 19,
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
                hp: 1500,
                attack: 29,
                defense: 14,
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
            //                                   hp atk def speed aggro reach every  xp  tall radius
            Species::SnowLeopard => spec(60, 14, 2, 6.8, 16.0, 1.8, 0.9, 16, 1.0, 0.5, Gait::Walk),
            Species::GreatLeopard => spec(1400, 27, 11, 7.0, 18.0, 2.4, 0.9, 150, 1.6, 0.8, Gait::Walk),
            Species::GiantSpider => spec(68, 13, 4, 5.0, 14.0, 1.9, 1.2, 15, 1.1, 0.8, Gait::Walk),
            Species::Spiderling => spec(18, 6, 0, 6.0, 12.0, 1.2, 0.7, 4, 0.4, 0.3, Gait::Walk),
            Species::BroodMother => spec(1600, 27, 12, 4.8, 16.0, 2.8, 1.2, 160, 2.2, 1.4, Gait::Walk),
            Species::LavaGuardian => spec(120, 21, 8, 3.8, 12.0, 2.2, 1.6, 26, 2.4, 0.7, Gait::Lava),
            Species::LavaTitan => spec(1950, 34, 16, 4.2, 16.0, 3.0, 1.5, 180, 3.6, 1.2, Gait::Lava),
            Species::IceSoldier => spec(82, 16, 6, 4.8, 15.0, 2.0, 1.2, 18, 1.9, 0.45, Gait::Walk),
            Species::IceKnight => spec(1650, 31, 15, 5.0, 16.0, 2.6, 1.2, 170, 2.6, 0.7, Gait::Walk),
            Species::Crocodile => spec(90, 19, 5, 6.0, 12.0, 2.0, 1.4, 20, 0.7, 0.8, Gait::Swim),
            Species::GreatCroc => spec(1700, 32, 14, 6.0, 16.0, 2.8, 1.3, 170, 1.1, 1.3, Gait::Swim),
        }
    }

    /// What guards the town at the end of a `theme` leg, and the two
    /// that keep it company.
    pub fn guardian_of(theme: Theme) -> (Species, Species) {
        match theme {
            Theme::Grassland => (Species::Guardian, Species::Wolf),
            Theme::SnowPeak => (Species::GreatLeopard, Species::SnowLeopard),
            Theme::SpiderCave => (Species::BroodMother, Species::GiantSpider),
            Theme::LavaCave => (Species::LavaTitan, Species::LavaGuardian),
            Theme::IceCave => (Species::IceKnight, Species::IceSoldier),
            Theme::River => (Species::GreatCroc, Species::Crocodile),
            Theme::Valley => (Species::Guardian, Species::Stag),
        }
    }

    /// What keeps a guardian company: its leg's own beasts.
    pub fn escort(self) -> Species {
        Theme::ALL
            .into_iter()
            .map(Species::guardian_of)
            .find(|(g, _)| *g == self)
            .map_or(Species::Wolf, |(_, e)| e)
    }

    /// How strong a venom its bite carries at level 1, if any: spiders
    /// poison, the bigger the stronger.
    pub fn venom(self) -> Option<f32> {
        match self {
            Species::Spiderling => Some(1.0),
            Species::GiantSpider => Some(2.0),
            Species::BroodMother => Some(3.5),
            _ => None,
        }
    }

    /// Whether it guards a town's road, its fall opening the gate.
    pub fn is_guardian(self) -> bool {
        matches!(
            self,
            Species::Guardian
                | Species::GreatLeopard
                | Species::BroodMother
                | Species::LavaTitan
                | Species::IceKnight
                | Species::GreatCroc
        )
    }

    pub fn name(self) -> &'static str {
        match self {
            Species::Wolf => "Wolf 狼",
            Species::Fox => "Fox 狐",
            Species::Stag => "Stag 雄鹿",
            Species::Deer => "Deer 鹿",
            Species::DireWolf => "Dire Wolf 恶狼",
            Species::Guardian => "Guardian 守关兽",
            Species::SnowLeopard => "Snow Leopard 雪豹",
            Species::GreatLeopard => "Great Leopard 雪豹王",
            Species::GiantSpider => "Giant Spider 巨蛛",
            Species::Spiderling => "Spiderling 幼蛛",
            Species::BroodMother => "Brood Mother 蛛后",
            Species::LavaGuardian => "Lava Guardian 熔岩卫士",
            Species::LavaTitan => "Lava Titan 熔岩巨人",
            Species::IceSoldier => "Ice Soldier 冰兵",
            Species::IceKnight => "Ice Knight 冰骑士",
            Species::Crocodile => "Crocodile 鳄鱼",
            Species::GreatCroc => "Great Croc 鳄王",
        }
    }

    /// Strength multiplier at `level`.
    pub fn scale(level: u8) -> f32 {
        1.0 + 0.34 * f32::from(level.saturating_sub(1))
    }
}
