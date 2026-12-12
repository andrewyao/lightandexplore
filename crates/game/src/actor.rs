//! The room's actors: heroes (players and bots), beasts, and turrets.
//! Server-only; snapshots carry `ActorState`.

use crate::beast::Species;
use crate::geom::Vec2;
use crate::item::{Equipment, Item, ItemAt, Pack};
use crate::model::{ActorId, ActorState, Body, Input, Look, flag};
use crate::physics::BODY_RADIUS;
use crate::stats::{Attributes, Class, Derived, derive};
use crate::world::ChunkKey;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    Alive,
    /// Down until the tick given: revive it before then, or it goes back
    /// to town.
    Downed { until: u32 },
}

#[derive(Clone, Debug)]
pub(crate) struct Actor {
    pub id: ActorId,
    pub body: Body,
    pub hp: u32,
    pub blood: u32,
    pub status: Status,
    /// The tick the next basic attack may land.
    pub ready: u32,
    pub skill_ready: [u32; 3],
    pub guard_until: u32,
    pub haste_until: u32,
    pub bless_until: u32,
    /// A leap draught lifts its jumps until this tick.
    pub leap_until: u32,
    /// The last tick it took damage.
    pub hurt_at: u32,
    /// `flag::HURT` and `flag::SWING`, for this tick only.
    pub pulse: u16,
    /// What it means to do this tick.
    pub input: Input,
    pub kind: Kind,
}

#[derive(Clone, Debug)]
pub(crate) enum Kind {
    Hero(Box<Hero>),
    Beast(Beast),
    Turret(Turret),
}

#[derive(Clone, Debug)]
pub(crate) struct Hero {
    pub class: Class,
    pub female: bool,
    /// A bot's name, by `world::hero_name`.
    pub name: u16,
    pub human: bool,
    /// The player a companion follows.
    pub owner: Option<ActorId>,
    /// Its companions in the room, each widening its backpack, as of
    /// this tick.
    pub helpers: u8,
    /// The player escorting it on an errand. Not a companion: it never
    /// fights, joins no party, and is never saved.
    pub ward_of: Option<ActorId>,
    /// Legs whose errand it has done, bit `n` for the road into town `n`.
    pub errands: u64,
    pub level: u8,
    pub xp: u32,
    pub base: Attributes,
    pub points: u16,
    pub gear: Equipment,
    pub pack: Pack,
    /// `derived` with any poison it suffers, and any glide, worked in.
    pub derived: Derived,
    pub poison: Option<Poison>,
    /// Its body's flying robe is open, as of the last step.
    pub gliding: bool,
    /// It stood within reach of a valley's rack last tick.
    pub at_rack: bool,
    /// Running to a party member, the room steering.
    pub rush: Option<Rush>,
    pub saved_town: u16,
    /// The furthest town it has reached in any room.
    pub furthest: u16,
    pub brain: Brain,
    /// A wild bot's spawn, so it does not spawn twice.
    pub home: Option<(ChunkKey, u8)>,
}

/// A spider's venom in a hero: it drains health and slows the step and
/// the hand, the more the stronger the spider, until it wears off.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Poison {
    pub until: u32,
    /// The biter's venom at its level: 1 for a young spiderling.
    pub strength: f32,
}

/// How long a bite's poison lasts, in seconds.
pub const POISON_SECONDS: u32 = 30;

/// A run to `to`: `best` is the nearest it has come, `since` the tick it
/// last came a metre nearer.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Rush {
    pub to: ActorId,
    pub best: f32,
    pub since: u32,
}

impl Poison {
    /// Share of full health it drains each second.
    pub fn drain(self) -> f32 {
        (0.003 * self.strength).min(0.012)
    }

    /// Share of walking speed it takes.
    pub fn slow(self) -> f32 {
        (0.04 * self.strength).min(0.35)
    }

    /// Share of dexterity it takes.
    pub fn numb(self) -> f32 {
        (0.05 * self.strength).min(0.4)
    }
}

impl Hero {
    /// What its backpack holds: its own share and one for each companion,
    /// whose finds it carries.
    pub fn slots(&self) -> usize {
        crate::item::BACKPACK * (1 + usize::from(self.helpers))
    }

    pub fn refresh(&mut self) {
        let mut base = self.base;
        // Shares of the whole dexterity each takes, so they add, not compound.
        let numb = self.poison.map_or(0.0, Poison::numb) + self.grip().map_or(0.0, |g| 1.0 - crate::physics::poise(g));
        if numb > 0.0 {
            let whole = derive(self.class, self.level, base, &self.gear).attrs.dex;
            base.dex = base.dex.saturating_sub((f32::from(whole) * numb).round() as u16);
        }
        self.derived = derive(self.class, self.level, base, &self.gear);
        if let Some(p) = self.poison {
            self.derived.speed *= 1.0 - p.slow();
        }
    }

    /// Poisoned by a bite of venom `strength`: for `POISON_SECONDS` more
    /// from `now`, at the strongest venom still in it.
    pub fn bitten(&mut self, strength: f32, now: u32) {
        let until = now + POISON_SECONDS * crate::TICK_HZ;
        let strength = self.poison.map_or(strength, |p| p.strength.max(strength));
        self.poison = Some(Poison { until, strength });
        self.refresh();
    }

    /// Its flying robe's grip while one is open over it.
    pub fn grip(&self) -> Option<f32> {
        self.pack.robe().filter(|_| self.gliding).map(crate::physics::grip)
    }

    /// Whether its hands are free for weapon and skills: always but in a
    /// glide on a robe of too little grip.
    pub fn armed(&self) -> bool {
        self.grip().is_none_or(crate::physics::armed)
    }

    /// Rids it of poison, as time or a fall does.
    pub fn cure(&mut self) {
        if self.poison.take().is_some() {
            self.refresh();
        }
    }

    pub fn item(&self, at: ItemAt) -> Option<&Item> {
        match at {
            ItemAt::Pack(i) => self.pack.items.get(usize::from(i)),
            ItemAt::Worn(s) => self.gear.get(s),
        }
    }

    pub fn item_mut(&mut self, at: ItemAt) -> Option<&mut Item> {
        match at {
            ItemAt::Pack(i) => self.pack.items.get_mut(usize::from(i)),
            ItemAt::Worn(s) => self.gear.get_mut(s),
        }
    }
}

/// A bot hero's working memory.
#[derive(Clone, Debug, Default)]
pub(crate) struct Brain {
    pub last_pos: Vec2,
    pub last_z: f32,
    pub stuck: u32,
    pub sidestep_until: u32,
    pub side: f32,
    /// Its place behind its owner.
    pub slot: u8,
}

#[derive(Clone, Debug)]
pub(crate) struct Beast {
    pub species: Species,
    pub level: u8,
    pub home: Vec2,
    pub chunk: ChunkKey,
    pub target: Option<ActorId>,
    pub wander: Option<Vec2>,
    pub wander_at: u32,
    /// Leashed: it walks home, heedless of prey, until it gets there.
    pub homing: bool,
    /// The town whose gate it guards.
    pub guards: Option<u16>,
    /// The player herding it on an errand. A herded deer is on the
    /// heroes' side, and belongs to no chunk.
    pub herd: Option<ActorId>,
}

#[derive(Clone, Debug)]
pub(crate) struct Turret {
    pub owner: ActorId,
    pub until: u32,
    pub attack: u32,
    pub crit: f32,
}

/// Who strikes, and how hard, frozen when a blow or shot leaves.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Striker {
    pub by: ActorId,
    pub attack: u32,
    pub crit: f32,
    pub hero: bool,
    /// The venom its bite carries, 0 for none.
    pub venom: f32,
}

impl Actor {
    pub fn alive(&self) -> bool {
        self.status == Status::Alive
    }

    pub fn hero(&self) -> Option<&Hero> {
        match &self.kind {
            Kind::Hero(h) => Some(h),
            _ => None,
        }
    }

    pub fn hero_mut(&mut self) -> Option<&mut Hero> {
        match &mut self.kind {
            Kind::Hero(h) => Some(h),
            _ => None,
        }
    }

    pub fn beast(&self) -> Option<&Beast> {
        match &self.kind {
            Kind::Beast(b) => Some(b),
            _ => None,
        }
    }

    /// Heroes, turrets, and herded deer are on one side; the beasts in
    /// the wild on the other.
    pub fn friendly(&self) -> bool {
        match &self.kind {
            Kind::Beast(b) => b.herd.is_some(),
            _ => true,
        }
    }

    /// The player whose errand it is in, as an escort's ward or a herded deer.
    pub fn charge_of(&self) -> Option<ActorId> {
        match &self.kind {
            Kind::Hero(h) => h.ward_of,
            Kind::Beast(b) => b.herd,
            Kind::Turret(_) => None,
        }
    }

    /// What beasts hunt: players, their companions, and their errands'
    /// charges. Bot heroes waiting in the wild are not prey.
    pub fn prey(&self) -> bool {
        self.charge_of().is_some() || self.hero().is_some_and(|h| h.human || h.owner.is_some())
    }

    pub fn max_hp(&self) -> u32 {
        match &self.kind {
            Kind::Hero(h) => h.derived.max_hp,
            Kind::Beast(b) => {
                (b.species.spec().hp as f32 * Species::scale(b.level)).round() as u32
            }
            Kind::Turret(_) => 200,
        }
    }

    pub fn max_blood(&self) -> u32 {
        self.hero().map_or(0, |h| h.derived.max_blood)
    }

    pub fn radius(&self) -> f32 {
        match &self.kind {
            Kind::Beast(b) => b.species.spec().radius,
            _ => BODY_RADIUS,
        }
    }

    /// From the feet to the top of the head.
    pub fn height(&self) -> f32 {
        match &self.kind {
            Kind::Hero(_) => 1.8,
            Kind::Beast(b) => b.species.spec().height,
            Kind::Turret(_) => 1.4,
        }
    }

    /// Whether its body reaches height `z`.
    pub fn spans(&self, z: f32) -> bool {
        (self.body.z - 0.2..=self.body.z + self.height()).contains(&z)
    }

    pub fn defense(&self) -> u32 {
        match &self.kind {
            Kind::Hero(h) => h.derived.defense,
            Kind::Beast(b) => {
                (b.species.spec().defense as f32 * Species::scale(b.level)).round() as u32
            }
            Kind::Turret(_) => 10,
        }
    }

    pub fn dodge(&self) -> f32 {
        match &self.kind {
            Kind::Hero(h) => h.derived.dodge,
            Kind::Beast(_) => 3.0,
            Kind::Turret(_) => 0.0,
        }
    }

    pub fn level(&self) -> u8 {
        match &self.kind {
            Kind::Hero(h) => h.level,
            Kind::Beast(b) => b.level,
            Kind::Turret(_) => 1,
        }
    }

    pub fn striker(&self, now: u32) -> Striker {
        let bless = if self.bless_until > now { 1.15 } else { 1.0 };
        let (attack, crit) = match &self.kind {
            Kind::Hero(h) => (h.derived.attack, h.derived.crit),
            Kind::Beast(b) => (
                (b.species.spec().attack as f32 * Species::scale(b.level)).round() as u32,
                5.0,
            ),
            Kind::Turret(t) => (t.attack, t.crit),
        };
        let venom = match &self.kind {
            Kind::Beast(b) => b.species.venom().map_or(0.0, |v| v * Species::scale(b.level)),
            _ => 0.0,
        };
        Striker {
            by: self.id,
            attack: (attack as f32 * bless).round() as u32,
            crit,
            hero: self.friendly(),
            venom,
        }
    }

    pub fn look(&self) -> Look {
        match &self.kind {
            Kind::Hero(h) => Look::Hero {
                class: h.class,
                female: h.female,
                weapon: h.gear.weapon(),
                shield: h.gear.shielded(),
                weapon_glow: h.gear.get(crate::item::Slot::MainHand).map_or(0, Item::glow),
                wheels: h.gear.rolls(),
            },
            Kind::Beast(b) => Look::Beast(b.species),
            Kind::Turret(_) => Look::Turret,
        }
    }

    pub fn state(&self, now: u32) -> ActorState {
        let mut flags = self.pulse;
        if !self.alive() {
            flags |= flag::DOWNED;
        }
        if self.guard_until > now {
            flags |= flag::GUARD;
        }
        let mut name = 0;
        if let Kind::Hero(h) = &self.kind {
            if !h.human {
                flags |= flag::BOT;
                name = h.name;
            }
            if h.owner.is_some() {
                flags |= flag::COMPANION;
            }
            if h.rush.is_some() {
                flags |= flag::RUSHING;
            }
        }
        if self.charge_of().is_some() {
            flags |= flag::WARD;
        }
        let max = self.max_hp().max(1);
        ActorState {
            id: self.id,
            look: self.look(),
            body: self.body,
            hp: ((u64::from(self.hp) * 100).div_ceil(u64::from(max))).min(100) as u8,
            level: self.level(),
            flags,
            name,
        }
    }
}
