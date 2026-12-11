//! Ids, bodies, inputs, and everything a snapshot carries about the world.

use serde::{Deserialize, Serialize};

use crate::beast::Species;
use crate::geom::{Vec2, finite};
use crate::item::{Base, Equipment, Grade, Material, Pack, Potion, ShotLook};
use crate::stats::{Attributes, Class, Derived};

pub const TICK_HZ: u32 = 20;
/// A replica sends its inputs this many ticks to a frame.
pub const INPUT_BUNDLE: usize = 3;

/// One socket. The shell numbers them.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ConnId(pub u64);

/// Anything in the world that moves: a hero, a beast, a turret.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ActorId(pub u32);

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Tick(pub u32);

/// Where an actor stands and the way it faces.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Body {
    pub pos: Vec2,
    #[serde(deserialize_with = "finite")]
    pub yaw: f32,
    /// Height of the feet.
    #[serde(deserialize_with = "finite")]
    pub z: f32,
    /// Rising speed, metres per second; 0 on the ground.
    #[serde(deserialize_with = "finite")]
    pub vz: f32,
    /// Way on, metres per second, while sliding on skis or ice or flying
    /// off either, or borne on a flying robe; zero underfoot anywhere else.
    pub glide: Vec2,
    /// A flying robe is open over it. `physics::step` alone sets it, so
    /// the room and its replicas agree on every tick of a glide.
    #[serde(default)]
    pub gliding: bool,
}

/// One tick of a player's intent.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Input {
    pub tick: Tick,
    /// `x` forward, `y` strafe right, each in [-1, 1].
    pub mv: Vec2,
    #[serde(deserialize_with = "finite")]
    pub yaw: f32,
    /// The attack button is held.
    pub attack: bool,
    /// 1 to 3 uses that skill this tick; 0 none.
    pub skill: u8,
    /// Jump, if standing.
    pub jump: bool,
}

impl Input {
    /// Movement no longer than 1, a yaw in [0, 2π), a skill that exists.
    pub fn clamped(self) -> Input {
        let len = self.mv.length();
        let mv = if len > 1.0 { self.mv * (1.0 / len) } else { self.mv };
        Input {
            mv,
            yaw: self.yaw.rem_euclid(std::f32::consts::TAU),
            skill: if self.skill <= 3 { self.skill } else { 0 },
            ..self
        }
    }
}

/// What an actor looks like.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Look {
    Hero {
        class: Class,
        female: bool,
        /// What it holds in the main hand, and how well it was made.
        weapon: Option<(crate::item::Base, crate::item::Grade)>,
        shield: bool,
        /// How mighty that weapon is, 0 to `item::MAX_GLOW`, for its aura.
        weapon_glow: u8,
        /// It rolls on wind fire wheels.
        wheels: bool,
    },
    Beast(Species),
    Turret,
}

pub mod flag {
    pub const DOWNED: u16 = 1;
    /// Shield Wall is up.
    pub const GUARD: u16 = 2;
    /// Struck this tick.
    pub const HURT: u16 = 4;
    /// Attacked this tick.
    pub const SWING: u16 = 8;
    /// A hero no human plays.
    pub const BOT: u16 = 16;
    /// A bot that follows a player.
    pub const COMPANION: u16 = 32;
    /// With `SWING`: the blow went to a beast behind.
    pub const BEHIND: u16 = 64;
    /// Running to a party member, the room steering.
    pub const RUSHING: u16 = 128;
    /// In a player's care on an errand: an escort's ward or a herded deer.
    pub const WARD: u16 = 256;
}

/// One actor as a snapshot shows it.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActorState {
    pub id: ActorId,
    pub look: Look,
    pub body: Body,
    /// Health in percent.
    pub hp: u8,
    pub level: u8,
    pub flags: u16,
    /// A bot hero's name, by `world::hero_name`.
    pub name: u16,
}

impl ActorState {
    pub fn downed(&self) -> bool {
        self.flags & flag::DOWNED != 0
    }

    /// Running to a party member, the room steering.
    pub fn rushing(&self) -> bool {
        self.flags & flag::RUSHING != 0
    }

    pub fn is_beast(&self) -> bool {
        matches!(self.look, Look::Beast(_))
    }

    pub fn is_hero(&self) -> bool {
        matches!(self.look, Look::Hero { .. })
    }
}

/// A shot in the air.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlightView {
    pub id: u32,
    pub pos: Vec2,
    #[serde(deserialize_with = "finite")]
    pub yaw: f32,
    #[serde(deserialize_with = "finite")]
    pub z: f32,
    /// Metres up per metre along.
    #[serde(deserialize_with = "finite")]
    pub rise: f32,
    pub look: ShotLook,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LootKind {
    Gold,
    Potion(Potion),
    Material(Material),
    Item(Base, Grade),
}

/// Something lying on the ground to pick up.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LootView {
    pub id: u32,
    pub pos: Vec2,
    pub kind: LootKind,
}

/// What happened this tick, for floating numbers, sounds, and toasts.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Event {
    Hit {
        target: ActorId,
        amount: u32,
        crit: bool,
    },
    Dodged {
        target: ActorId,
    },
    Healed {
        target: ActorId,
        amount: u32,
    },
    Downed {
        who: ActorId,
    },
    Revived {
        who: ActorId,
    },
    Respawned {
        who: ActorId,
    },
    Died {
        who: ActorId,
    },
    LevelUp {
        who: ActorId,
        level: u8,
    },
    /// A guardian fell; town `town`'s gates open.
    Slain {
        town: u16,
    },
    /// `who` reached town `town` and saved there.
    Saved {
        who: ActorId,
        town: u16,
    },
    Burst {
        at: Vec2,
        #[serde(deserialize_with = "finite")]
        radius: f32,
    },
    Skill {
        who: ActorId,
        skill: crate::stats::Skill,
    },
}

/// One hero in the room's roster: a player or a player's companion.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Member {
    pub id: ActorId,
    pub name: String,
    pub class: Class,
    pub level: u8,
    /// `None` for a player; the player it follows for a companion.
    pub owner: Option<ActorId>,
    /// The player leading its party.
    pub leader: ActorId,
    pub online: bool,
}

/// Your party, as you see it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PartyView {
    pub leader: ActorId,
    /// Players and companions, leader first.
    pub members: Vec<ActorId>,
    /// Players asking the leader to join. Only the leader sees them.
    pub requests: Vec<Request>,
}

/// A player asking a leader to go to `to`, one of its party, `way`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub who: ActorId,
    pub to: ActorId,
    pub way: crate::wire::Way,
}

/// Your own hero in full, sent when it changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sheet {
    pub class: Class,
    pub level: u8,
    pub xp: u32,
    pub xp_next: u32,
    pub points: u16,
    pub base: Attributes,
    pub derived: Derived,
    pub gear: Equipment,
    pub pack: Pack,
    pub saved_town: u16,
    /// What undo would take back, while it still can.
    pub undo: Option<String>,
    /// What the backpack holds, companions' shares included.
    pub slots: u16,
}

/// Your hero's pools and timers, every tick.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vitals {
    pub hp: u32,
    pub max_hp: u32,
    pub blood: u32,
    pub max_blood: u32,
    /// Tenths of a second until each skill is ready.
    pub cooldowns: [u16; 3],
    /// Seconds left on a shrine's blessing.
    pub blessed: u16,
    /// Seconds until you go back to town, while downed.
    pub downed: Option<u8>,
    /// Tenths of a second left on a leap draught.
    pub leap: u16,
    /// Seconds left on a spider's poison.
    pub poisoned: u16,
    /// The party member you are running to.
    pub rush: Option<ActorId>,
    /// Your errand under way.
    pub errand: Option<crate::errand::ErrandView>,
    /// The errand the town you stand in offers you.
    pub offer: Option<crate::errand::Errand>,
}
