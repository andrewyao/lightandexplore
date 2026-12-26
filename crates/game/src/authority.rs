//! The server half. One `Room` per room name: membership, the world as far
//! as anyone has walked, every actor, and the tick.
//!
//! The first player to join is the host, and the host's saved world seeds
//! the room. Everyone arrives on their own, in a party of one with their
//! companions, and may ask to go to another player: that player's leader
//! lets them in, and they run or teleport there.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::actor::{Actor, Brain, Hero, Kind, Status};
use crate::geom::{Vec2, facing};
use crate::item::{Base, Item, Potion, Slot};
use crate::model::{
    ActorId, Body, ConnId, Event, FlightView, INPUT_BUNDLE, Input, LootKind, LootView, Member, PartyView, Request, Sheet, TICK_HZ, Tick, Vitals, flag,
};
use crate::rng::Rng;
use crate::rooms::{Stage, Summary};
use crate::save::{CharacterSave, Companion, MAX_COMPANIONS, WorldSave, clean_name};
use crate::stats::{Attr, Class, MAX_LEVEL, POINTS_PER_LEVEL, xp_to_next};
use crate::wire::{self, Action, ClientMsg, Frame, ServerMsg, Ware, Way, WireError};
use crate::world::{ChunkKey, MAX_TOWNS, Map, PropKind};

pub const MAX_PLAYERS: usize = 8;
pub const MAX_PARTY: usize = 6;
/// A dropped player keeps their hero this many ticks.
pub const GRACE_TICKS: u32 = 10 * TICK_HZ;
/// Inputs beyond this per player drop the oldest. Room for a bundle to
/// land while the last one still drains.
const MAX_QUEUED: usize = 2 * INPUT_BUNDLE + 2;
/// Chunks within this many rings of a player are sent to them.
pub const SEND_RINGS: i32 = 3;
/// A sent chunk is forgotten past this many rings.
const FORGET_RINGS: u32 = 5;
/// Chunks within this many rings of a player are awake: their beasts roam.
const WAKE_RINGS: i32 = 2;
const SLEEP_RINGS: u32 = 3;
/// New chunks per player per tick.
const CHUNKS_PER_TICK: usize = 4;
/// Actors, shots, and events within this of a player reach them.
pub const VIEW: f32 = 70.0;
/// How near another hero must stand to be handed an item.
pub const GIVE_REACH: f32 = 4.0;
/// A player this near a chest's, ore's, or log's middle walks into it.
const GRAB_REACH: f32 = 2.0;
/// A running hero takes this many steps a tick.
pub const RUSH_STEPS: u32 = 10;
/// A run ends this near the one it runs to.
pub const RUSH_ARRIVE: f32 = 3.0;
/// A run that comes no metre nearer in this long is stuck.
const RUSH_STUCK: u32 = TICK_HZ;
pub const DOWNED_TICKS: u32 = 20 * TICK_HZ;
/// How long a leap draught lasts.
pub const LEAP_TICKS: u32 = 30 * TICK_HZ;
/// A cleared beast camp comes back after this.
const RESPAWN_TICKS: u32 = 4 * 60 * TICK_HZ;
/// Ore and logs grow back after this.
const REGROW_TICKS: u32 = 3 * 60 * TICK_HZ;
const LOOT_TICKS: u32 = 3 * 60 * TICK_HZ;
const SAVE_EVERY: u32 = 2 * TICK_HZ;

/// Players' ids are random and start here; bots and beasts count up from one
/// and never reach it. So an id from a room that has since started over belongs
/// to nobody in the new one, and its player joins afresh with its own hero.
pub const FIRST_PLAYER: u32 = 1 << 31;

/// Where frames go.
pub use lightrooms::To;

/// What a call into the room produced: frames to send, sockets to close.
pub type Step = lightrooms::Step<Frame>;

/// `Step`'s frame builders. A trait, since `Step` is lightrooms'.
trait Emit {
    fn one(&mut self, conn: ConnId, msg: &ServerMsg);
    fn all(&mut self, msg: &ServerMsg);
}

impl Emit for Step {
    fn one(&mut self, conn: ConnId, msg: &ServerMsg) {
        self.send.push((To::One(conn), wire::frame(msg)));
    }

    fn all(&mut self, msg: &ServerMsg) {
        self.send.push((To::All, wire::frame(msg)));
    }
}

#[derive(Debug)]
struct Human {
    name: String,
    conn: Option<ConnId>,
    /// Set while disconnected: the hero goes at this tick.
    grace_until: Option<u32>,
    /// Join order, for handing on the host.
    order: u64,
    inputs: VecDeque<Input>,
    ack: Tick,
    /// Chunks this player has been sent.
    known: BTreeSet<ChunkKey>,
    sheet: Option<Sheet>,
    party: Option<Option<PartyView>>,
    save: Option<CharacterSave>,
    save_due: u32,
    undo: Option<undo::Undo>,
}

#[derive(Debug, Clone)]
struct Party {
    /// Players, leader first. Companions go where their owners go.
    players: Vec<ActorId>,
    /// Players asking in, to whom in the party, and how they would get there.
    requests: BTreeMap<ActorId, (ActorId, Way)>,
}

#[derive(Clone, Debug)]
pub(crate) struct Flight {
    pub id: u32,
    pub striker: crate::actor::Striker,
    pub pos: Vec2,
    pub yaw: f32,
    pub z: f32,
    /// Metres up per metre along.
    pub rise: f32,
    /// Metres per tick.
    pub speed: f32,
    pub left: f32,
    pub power: f32,
    pub hit: Vec<ActorId>,
    pub look: crate::item::ShotLook,
    pub impact: crate::item::Impact,
}

#[derive(Clone, Debug)]
pub(crate) enum Goods {
    Gold(u32),
    Potion(Potion),
    Material(crate::item::Material, u16),
    Item(Item),
}

#[derive(Clone, Debug)]
pub(crate) struct Loot {
    pub pos: Vec2,
    pub goods: Goods,
    pub until: u32,
}

#[derive(Debug)]
pub struct Room {
    pub(crate) rng: Rng,
    /// Draws players' ids, apart from `rng` so the world does not depend on
    /// who joins.
    ids: Rng,
    pub(crate) now: u32,
    next_id: u32,
    pub(crate) map: Option<Map>,
    /// The furthest town whose guardian has fallen.
    reached: u16,
    host: Option<ActorId>,
    humans: BTreeMap<ActorId, Human>,
    conns: BTreeMap<ConnId, ActorId>,
    pub(crate) actors: BTreeMap<ActorId, Actor>,
    pub(crate) flights: Vec<Flight>,
    pub(crate) next_flight: u32,
    pub(crate) loot: BTreeMap<u32, Loot>,
    next_loot: u32,
    parties: BTreeMap<ActorId, Party>,
    /// Each player's errand under way.
    pub(crate) errands: BTreeMap<ActorId, crate::errand::Run>,
    /// Awake chunks and the actors they spawned.
    pub(crate) awake: BTreeMap<ChunkKey, Vec<ActorId>>,
    /// Chunks whose beasts were all slain, until they come back.
    pub(crate) cleared: BTreeMap<ChunkKey, u32>,
    /// Bot heroes recruited from their spawn.
    taken: BTreeSet<(ChunkKey, u8)>,
    /// Used-up props, until they come back (`u32::MAX`: never).
    pub(crate) opened: BTreeMap<(ChunkKey, u16), u32>,
    pub(crate) events: Vec<(Vec2, Event)>,
    pub(crate) notices: Vec<(ActorId, String)>,
    opened_now: Vec<(ChunkKey, u16)>,
    roster_sent: Option<(Option<ActorId>, Vec<Member>)>,
    slain_sent: usize,
    next_order: u64,
}

impl Room {
    pub fn new(seed: u64) -> Room {
        Room {
            rng: Rng::new(seed),
            ids: Rng::new(!seed),
            now: 0,
            next_id: 1,
            map: None,
            reached: 0,
            host: None,
            humans: BTreeMap::new(),
            conns: BTreeMap::new(),
            actors: BTreeMap::new(),
            flights: Vec::new(),
            next_flight: 1,
            loot: BTreeMap::new(),
            next_loot: 1,
            parties: BTreeMap::new(),
            errands: BTreeMap::new(),
            awake: BTreeMap::new(),
            cleared: BTreeMap::new(),
            taken: BTreeSet::new(),
            opened: BTreeMap::new(),
            events: Vec::new(),
            notices: Vec::new(),
            opened_now: Vec::new(),
            roster_sent: None,
            slain_sent: 0,
            next_order: 0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.humans.is_empty()
    }

    pub fn summary(&self) -> Summary {
        Summary {
            players: self.humans.len().min(255) as u8,
            host: self.host.and_then(|h| self.humans.get(&h)).map(|h| h.name.clone()),
            stage: Stage::Playing,
        }
    }

    pub(crate) fn fresh_id(&mut self) -> ActorId {
        let id = ActorId(self.next_id);
        self.next_id = self.next_id.wrapping_add(1).max(1);
        id
    }

    fn player_id(&mut self) -> ActorId {
        loop {
            let id = ActorId(self.ids.next_u64() as u32 | FIRST_PLAYER);
            if !self.humans.contains_key(&id) {
                return id;
            }
        }
    }

    pub(crate) fn map(&self) -> &Map {
        self.map.as_ref().expect("a room with actors has a map")
    }

    // ---- membership -------------------------------------------------------

    /// A socket's first frame.
    pub fn join(&mut self, conn: ConnId, hello: &[u8]) -> Result<Step, WireError> {
        let ClientMsg::Hello {
            name,
            hero,
            save,
            world,
            resume,
        } = wire::decode_client(hello)?
        else {
            return Err(WireError::Unexpected);
        };
        let name = clean_name(&name);
        let mut step = Step::default();
        if let Some(id) = resume
            && let Some(h) = self.humans.get_mut(&id)
            && h.name == name
        {
            if let Some(old) = h.conn.replace(conn) {
                self.conns.remove(&old);
                step.one(old, &ServerMsg::Replaced);
                step.close.push(old);
            }
            h.grace_until = None;
            h.known.clear();
            h.sheet = None;
            h.party = None;
            // A new socket means a new replica, which counts its inputs
            // from one again.
            h.inputs.clear();
            h.ack = Tick(0);
            self.conns.insert(conn, id);
            self.welcome(conn, id, &mut step);
            return Ok(step);
        }
        if self.humans.len() >= MAX_PLAYERS {
            step.one(conn, &ServerMsg::Refused(format!("This room already has {MAX_PLAYERS} players.")));
            step.close.push(conn);
            return Ok(step);
        }
        if self.map.is_none() {
            let seed = world.as_ref().map_or_else(|| self.rng.next_u64(), |w| w.seed);
            self.map = Some(Map::new(seed));
        }
        let seed = self.map().seed;
        if let Some(w) = world
            && w.seed == seed
        {
            self.advance(w.reached.min(MAX_TOWNS as u16 - 1));
        }
        let save = save
            .and_then(CharacterSave::sanitized)
            .unwrap_or_else(|| CharacterSave::new(hero.class, hero.female));
        // A hero's progress is its own: the towns it reached in any room
        // open here too, and it wakes in its own town. One that has never
        // left the first town starts beside the host instead.
        self.advance(save.furthest);
        let town = if save.furthest > 0 {
            save.town
        } else {
            self.host.and_then(|h| self.actors.get(&h)).and_then(Actor::hero).map_or(0, |h| h.saved_town)
        };
        let id = self.spawn_hero(&save, town, true, None, None);
        for (i, c) in save.companions.iter().enumerate() {
            let cs = companion_save(c);
            let cid = self.spawn_hero(&cs, town, false, Some(id), None);
            if let Some(h) = self.actors.get_mut(&cid).and_then(Actor::hero_mut) {
                h.name = c.name;
                h.brain.slot = i as u8;
            }
        }
        self.humans.insert(
            id,
            Human {
                name,
                conn: Some(conn),
                grace_until: None,
                order: self.next_order,
                inputs: VecDeque::new(),
                ack: Tick(0),
                known: BTreeSet::new(),
                sheet: None,
                party: None,
                save: None,
                save_due: 0,
                undo: None,
            },
        );
        self.next_order += 1;
        self.conns.insert(conn, id);
        self.parties.insert(
            id,
            Party {
                players: vec![id],
                requests: BTreeMap::new(),
            },
        );
        if self.host.is_none() {
            self.host = Some(id);
        }
        self.welcome(conn, id, &mut step);
        Ok(step)
    }

    fn welcome(&mut self, conn: ConnId, id: ActorId, step: &mut Step) {
        let map = self.map();
        step.one(
            conn,
            &ServerMsg::Welcome {
                you: id,
                host: self.host,
                seed: map.seed,
                tick: Tick(self.now),
            },
        );
        step.one(conn, &ServerMsg::Towns(map.route.towns.clone()));
        step.one(
            conn,
            &ServerMsg::Progress {
                slain: map.slain.iter().copied().collect(),
            },
        );
        step.one(
            conn,
            &ServerMsg::World(WorldSave {
                seed: map.seed,
                reached: self.reached,
            }),
        );
        let (host, members) = self.roster();
        step.one(conn, &ServerMsg::Roster { host, members });
    }

    /// Makes a hero from `save` in town `town`, and returns its id.
    fn spawn_hero(&mut self, save: &CharacterSave, town: u16, human: bool, owner: Option<ActorId>, home: Option<(ChunkKey, u8)>) -> ActorId {
        let id = if human { self.player_id() } else { self.fresh_id() };
        let center = self
            .map
            .as_ref()
            .and_then(|m| m.route.towns.get(usize::from(town)).copied())
            .unwrap_or(Vec2::ZERO);
        let a = self.rng.range(0.0, std::f32::consts::TAU);
        let pos = center + facing(a) * self.rng.range(2.0, 5.0);
        let mut hero = Hero {
            class: save.class,
            female: save.female,
            name: 0,
            human,
            owner,
            helpers: 0,
            ward_of: None,
            errands: save.errands,
            level: save.level,
            xp: save.xp,
            base: save.base,
            points: save.points,
            gear: save.gear.clone(),
            pack: save.pack.clone(),
            derived: Default::default(),
            poison: None,
            gliding: false,
            at_rack: false,
            rush: None,
            saved_town: town,
            furthest: save.furthest.max(town),
            brain: Brain::default(),
            home,
        };
        hero.refresh();
        let (hp, blood) = (hero.derived.max_hp, hero.derived.max_blood);
        self.actors.insert(
            id,
            Actor {
                id,
                body: Body { yaw: a, ..Body::default() },
                hp,
                blood,
                status: Status::Alive,
                ready: 0,
                skill_ready: [0; 3],
                guard_until: 0,
                haste_until: 0,
                bless_until: 0,
                leap_until: 0,
                hurt_at: 0,
                pulse: 0,
                input: Input::default(),
                kind: Kind::Hero(Box::new(hero)),
            },
        );
        self.place(id, pos);
        id
    }

    pub(crate) fn spawn_bot(&mut self, class: Class, level: u8, at: Vec2, name: u16, female: bool, home: Option<(ChunkKey, u8)>) -> ActorId {
        let mut save = CharacterSave::new(class, female);
        save.level = level.clamp(1, MAX_LEVEL);
        let lvl = u16::from(save.level) - 1;
        save.base = class.base().plus(class.growth(), lvl);
        for _ in 0..lvl * POINTS_PER_LEVEL {
            let a = bot_attr(class, &save.base);
            *save.base.get_mut(a) += 1;
        }
        for (_, item) in save.gear.iter_mut() {
            item.level = save.level;
        }
        save.pack = crate::item::Pack {
            potions: BTreeMap::new(),
            gold: 0,
            ..Default::default()
        };
        let id = self.spawn_hero(&save, 0, false, None, home);
        self.place(id, at);
        if let Some(h) = self.actors.get_mut(&id).and_then(|a| a.hero_mut()) {
            h.name = name;
        }
        id
    }

    /// The socket closed. The hero waits out the grace.
    pub fn leave(&mut self, conn: ConnId) -> Step {
        if let Some(id) = self.conns.remove(&conn)
            && let Some(h) = self.humans.get_mut(&id)
            && h.conn == Some(conn)
        {
            h.conn = None;
            h.grace_until = Some(self.now + GRACE_TICKS);
        }
        Step::default()
    }

    /// One frame from a joined socket.
    pub fn frame(&mut self, conn: ConnId, bytes: &[u8]) -> Result<Step, WireError> {
        let msg = wire::decode_client(bytes)?;
        let Some(&id) = self.conns.get(&conn) else {
            return Err(WireError::Unexpected);
        };
        let mut step = Step::default();
        match msg {
            ClientMsg::Hello { .. } => return Err(WireError::Unexpected),
            ClientMsg::Input(input) => self.queue_inputs(id, [input]),
            ClientMsg::Inputs(inputs) => self.queue_inputs(id, inputs),
            ClientMsg::Act(action) => self.act_and_remember(id, action),
            ClientMsg::Leave => {
                self.conns.remove(&conn);
                self.remove_human(id);
                step.close.push(conn);
            }
        }
        Ok(step)
    }

    /// Queues inputs newer than any acked or queued.
    fn queue_inputs(&mut self, id: ActorId, inputs: impl IntoIterator<Item = Input>) {
        let Some(h) = self.humans.get_mut(&id) else {
            return;
        };
        for input in inputs {
            if input.tick > h.ack && h.inputs.back().is_none_or(|i| input.tick > i.tick) {
                if h.inputs.len() == MAX_QUEUED {
                    h.inputs.pop_front();
                }
                h.inputs.push_back(input.clamped());
            }
        }
    }

    fn remove_human(&mut self, id: ActorId) {
        if self.humans.remove(&id).is_none() {
            return;
        }
        self.end_errand(id);
        let companions: Vec<ActorId> = self.companions_of(id);
        for c in companions {
            self.actors.remove(&c);
        }
        self.actors.remove(&id);
        self.leave_party(id);
        self.parties.remove(&id);
        for p in self.parties.values_mut() {
            p.requests.remove(&id);
            p.requests.retain(|_, (to, _)| *to != id);
        }
        if self.host == Some(id) {
            self.host = self.humans.iter().min_by_key(|(_, h)| h.order).map(|(id, _)| *id);
        }
    }

    pub(crate) fn companions_of(&self, owner: ActorId) -> Vec<ActorId> {
        self.actors
            .values()
            .filter(|a| a.hero().is_some_and(|h| h.owner == Some(owner)))
            .map(|a| a.id)
            .collect()
    }

    // ---- parties ------------------------------------------------------------

    /// The leader of the party `player` is in.
    pub(crate) fn party_of(&self, player: ActorId) -> Option<ActorId> {
        self.parties.iter().find(|(_, p)| p.players.contains(&player)).map(|(l, _)| *l)
    }

    /// Every hero in the party led by `leader`, companions included.
    pub(crate) fn party_heroes(&self, leader: ActorId) -> Vec<ActorId> {
        let Some(p) = self.parties.get(&leader) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for &pl in &p.players {
            out.push(pl);
            out.extend(self.companions_of(pl));
        }
        out
    }

    /// The party of any hero: a companion's is its owner's.
    pub(crate) fn party_of_hero(&self, hero: ActorId) -> Option<ActorId> {
        let owner = self.actors.get(&hero).and_then(Actor::hero).and_then(|h| h.owner).unwrap_or(hero);
        self.party_of(owner)
    }

    fn party_size(&self, leader: ActorId) -> usize {
        self.party_heroes(leader).len()
    }

    /// Takes `player` out of whatever party it is in, back into its own.
    fn leave_party(&mut self, player: ActorId) {
        if let Some(leader) = self.party_of(player)
            && leader != player
            && let Some(p) = self.parties.get_mut(&leader)
        {
            p.players.retain(|x| *x != player);
        }
        // A leader leaving breaks up the party it led.
        if let Some(p) = self.parties.get_mut(&player) {
            let others: Vec<ActorId> = p.players.iter().copied().filter(|x| *x != player).collect();
            p.players.retain(|x| *x == player);
            for o in others {
                self.parties.insert(
                    o,
                    Party {
                        players: vec![o],
                        requests: BTreeMap::new(),
                    },
                );
            }
        }
        if self.humans.contains_key(&player) && !self.parties.contains_key(&player) {
            self.parties.insert(
                player,
                Party {
                    players: vec![player],
                    requests: BTreeMap::new(),
                },
            );
        }
    }

    /// A player's name, or a bot hero's.
    fn name_of(&self, id: ActorId) -> String {
        match self.humans.get(&id) {
            Some(h) => h.name.clone(),
            None => self
                .actors
                .get(&id)
                .and_then(Actor::hero)
                .map_or_else(String::new, |h| crate::world::hero_name(h.name).to_string()),
        }
    }

    pub(crate) fn note(&mut self, who: ActorId, text: impl Into<String>) {
        self.notices.push((who, text.into()));
    }

    // ---- actions ------------------------------------------------------------

    fn act(&mut self, id: ActorId, action: Action) {
        let Some(me) = self.actors.get(&id) else {
            return;
        };
        let alive = me.alive();
        let pos = me.body.pos;
        match action {
            Action::Respawn => {
                if !alive {
                    self.respawn(id);
                }
            }
            Action::Ask { to, way } => self.ask(id, to, way),
            Action::Decide { who, accept } => self.decide(id, who, accept),
            Action::Kick(who) => {
                if who != id && self.party_of(who) == Some(id) {
                    self.leave_party(who);
                    let name = self.name_of(id);
                    self.note(who, format!("{name} sent you out of the party."));
                }
            }
            Action::LeaveParty => {
                if self.party_of(id) != Some(id) {
                    self.leave_party(id);
                    self.note(id, "You left the party.");
                }
            }
            Action::Dismiss(who) => {
                let mine = self.actors.get(&who).and_then(Actor::hero).is_some_and(|h| h.owner == Some(id));
                if mine {
                    self.actors.remove(&who);
                    self.note(id, "Your companion heads home.");
                }
            }
            _ if !alive => {}
            Action::Equip(i) => self.equip(id, usize::from(i)),
            Action::Unequip(slot) => self.with_hero(id, |h| {
                if h.pack.items.len() < h.slots()
                    && let Some(item) = h.gear.take(slot)
                {
                    h.pack.items.push(item);
                }
                h.refresh();
            }),
            Action::Discard(i) => self.with_hero(id, |h| {
                if usize::from(i) < h.pack.items.len() {
                    h.pack.items.remove(usize::from(i));
                }
            }),
            Action::Spend(attr) => self.with_hero(id, |h| {
                if h.points > 0 {
                    h.points -= 1;
                    *h.base.get_mut(attr) = h.base.get(attr).saturating_add(1);
                    h.refresh();
                }
            }),
            Action::Drink(p) => self.drink(id, p),
            Action::Sell(i) => {
                if self.in_town(pos).is_none() {
                    return self.note(id, "Sell to the merchant in town.");
                }
                let mut sold = None;
                self.with_hero(id, |h| {
                    if usize::from(i) < h.pack.items.len() {
                        let item = h.pack.items.remove(usize::from(i));
                        h.pack.add_gold(item.value());
                        sold = Some((item.name(), item.value()));
                    }
                });
                if let Some((name, v)) = sold {
                    self.note(id, format!("Sold {name} for {v} gold."));
                }
            }
            Action::Buy(ware) => self.buy(id, ware),
            Action::Give { item, to } => self.give(id, usize::from(item), to),
            Action::Use { chunk, prop } => self.use_prop(id, chunk, prop),
            Action::Recruit(who) => self.recruit(id, who),
            Action::Forge { base, material, timing } => self.forge(id, base, material, timing),
            Action::Enhance(at) => self.enhance(id, at),
            Action::Undo => self.undo(id),
            Action::Travel(to) => self.travel(id, pos, to),
            Action::Retrain(class) => self.retrain(id, pos, class),
            Action::Errand => self.take_errand(id),
            Action::DropErrand => self.fail_errand(id, "You gave it up."),
        }
    }

    /// Whether `who` is another player, online and standing.
    fn reachable(&self, id: ActorId, who: ActorId) -> bool {
        who != id && self.humans.get(&who).is_some_and(|h| h.conn.is_some()) && self.actors.get(&who).is_some_and(Actor::alive)
    }

    /// `id` sets off for `to`, `way`, if both stand and `to` is online.
    fn go_to(&mut self, id: ActorId, to: ActorId, way: Way) {
        let up = self.actors.get(&id).is_some_and(Actor::alive);
        if !up || !self.reachable(id, to) {
            return;
        }
        let name = self.name_of(to);
        match way {
            Way::Teleport => {
                self.put_behind(id, to);
                self.end_rush(id);
                self.note(id, format!("You go to {name}."));
            }
            Way::Run => {
                let best = self.actors[&id].body.pos.distance(self.actors[&to].body.pos);
                let since = self.now;
                self.with_hero(id, |h| h.rush = Some(crate::actor::Rush { to, best, since }));
                self.note(id, format!("You run to {name}."));
            }
        }
    }

    fn end_rush(&mut self, id: ActorId) {
        self.with_hero(id, |h| h.rush = None);
    }

    /// `id` up to two meters behind `who`, short of anything solid.
    fn put_behind(&mut self, id: ActorId, who: ActorId) {
        let Some(target) = self.actors.get(&who) else {
            return;
        };
        let from = target.body.pos;
        let behind = from - facing(target.body.yaw) * 2.0;
        let to = crate::physics::slide(from, behind, crate::physics::BODY_RADIUS, self.map());
        self.place(id, to);
    }

    /// Stands `id` on the ground at `pos`.
    pub(crate) fn place(&mut self, id: ActorId, pos: Vec2) {
        let z = self.map.as_mut().map_or(0.0, |m| m.ensure(ChunkKey::of(pos)).height(pos));
        if let Some(a) = self.actors.get_mut(&id) {
            a.body.pos = pos;
            a.body.z = z;
            a.body.vz = 0.0;
        }
    }

    pub(crate) fn with_hero(&mut self, id: ActorId, f: impl FnOnce(&mut Hero)) {
        if let Some(h) = self.actors.get_mut(&id).and_then(Actor::hero_mut) {
            f(h);
        }
    }

    fn equip(&mut self, id: ActorId, i: usize) {
        let mut refused = None;
        self.with_hero(id, |h| {
            let Some(item) = h.pack.items.get(i) else {
                return;
            };
            if !item.base.usable_by(h.class) {
                refused = Some(format!("A {} can't use a {}.", h.class.name(), item.base.name()));
                return;
            }
            if !item.wearable_at(h.level) {
                refused = Some(format!("Needs level {}.", item.level));
                return;
            }
            let Some(mut slot) = item.base.slot() else {
                refused = Some(format!("A {} is carried, not worn.", item.base.name()));
                return;
            };
            if slot == Slot::Ring1 && h.gear.get(Slot::Ring1).is_some() && h.gear.get(Slot::Ring2).is_none() {
                slot = Slot::Ring2;
            }
            let item = h.pack.items.remove(i);
            // A two-handed bow or gun leaves no hand for a shield.
            if slot == Slot::MainHand
                && item.base.ranged()
                && let Some(s) = h.gear.take(Slot::OffHand)
            {
                h.pack.items.push(s);
            }
            if slot == Slot::OffHand && h.gear.weapon_kind().is_some_and(Base::ranged) {
                refused = Some("Both hands are on your weapon.".into());
                h.pack.items.insert(i, item);
                return;
            }
            if let Some(old) = h.gear.put(slot, item) {
                h.pack.items.push(old);
            }
            h.refresh();
        });
        if let Some(r) = refused {
            self.note(id, r);
        }
        self.clamp_pools(id);
    }

    /// Health and blood within maxes that gear may have just lowered.
    fn clamp_pools(&mut self, id: ActorId) {
        if let Some(a) = self.actors.get_mut(&id) {
            let (hp, b) = (a.max_hp(), a.max_blood());
            a.hp = a.hp.min(hp);
            a.blood = a.blood.min(b);
        }
    }

    fn drink(&mut self, id: ActorId, p: Potion) {
        let has = self.actors.get(&id).and_then(Actor::hero).is_some_and(|h| h.pack.potions(p) > 0);
        if !has {
            return self.note(id, format!("No {} left.", p.name()));
        }
        let Some(me) = self.actors.get(&id) else {
            return;
        };
        let pos = me.body.pos;
        match p {
            Potion::Leap => {
                if !me.alive() {
                    return;
                }
                self.with_hero(id, |h| {
                    h.pack.take_potion(p);
                });
                let until = self.now + LEAP_TICKS;
                if let Some(a) = self.actors.get_mut(&id) {
                    a.leap_until = until;
                }
                self.note(id, "Your legs feel light.");
            }
            Potion::Health | Potion::Blood => {
                if !me.alive() {
                    return;
                }
                self.with_hero(id, |h| {
                    h.pack.take_potion(p);
                });
                if let Some(a) = self.actors.get_mut(&id) {
                    if p == Potion::Health {
                        let add = a.max_hp() / 2;
                        a.hp = (a.hp + add).min(a.max_hp());
                        self.events.push((pos, Event::Healed { target: id, amount: add }));
                    } else {
                        a.blood = (a.blood + a.max_blood() / 2).min(a.max_blood());
                    }
                }
            }
            Potion::Revive => {
                let ally = self
                    .actors
                    .values()
                    .filter(|a| a.hero().is_some() && !a.alive() && a.id != id)
                    .filter(|a| a.body.pos.distance(pos) <= 3.5)
                    .min_by(|a, b| a.body.pos.distance(pos).total_cmp(&b.body.pos.distance(pos)))
                    .map(|a| a.id);
                let target = match (ally, self.actors.get(&id).is_some_and(Actor::alive)) {
                    (Some(a), _) => a,
                    (None, false) => id,
                    (None, true) => return self.note(id, "No one nearby needs reviving."),
                };
                self.with_hero(id, |h| {
                    h.pack.take_potion(p);
                });
                self.revive(target, 0.6);
            }
        }
    }

    pub(crate) fn in_town(&self, pos: Vec2) -> Option<u16> {
        let map = self.map.as_ref()?;
        map.route.town_at(pos).filter(|t| map.gate_open(*t))
    }

    /// `id` hands its pack's item `i` to the hero `to` beside it. A bot
    /// has no hands for its pack, so it puts on what it can wear and beats
    /// what it has.
    fn give(&mut self, id: ActorId, i: usize, to: ActorId) {
        let Some(from) = self.actors.get(&id).filter(|a| a.alive()) else {
            return;
        };
        let Some(r) = self.actors.get(&to).filter(|r| to != id && r.alive()) else {
            return self.note(id, "There is no one to give it to.");
        };
        let Some(rh) = r.hero() else {
            return self.note(id, "Only a hero can take it.");
        };
        if rh.owner == Some(id) {
            return self.offer_companion(id, i, to);
        }
        if from.body.pos.distance(r.body.pos) > GIVE_REACH {
            return self.note(id, "Stand closer to give it.");
        }
        if rh.pack.items.len() >= rh.slots() {
            return self.note(id, "Their pack is full.");
        }
        let bot = !rh.human;
        let Some(item) = self
            .actors
            .get_mut(&id)
            .and_then(Actor::hero_mut)
            .and_then(|h| (i < h.pack.items.len()).then(|| h.pack.items.remove(i)))
        else {
            return;
        };
        let name = item.name();
        let giver = self.name_of(id);
        let mut worn = false;
        self.with_hero(to, |h| {
            let slot = item.base.slot().filter(|s| *s != Slot::OffHand);
            let better = slot.is_some_and(|s| h.gear.get(s).is_none_or(|old| item.level > old.level || item.grade > old.grade));
            if let Some(slot) = slot
                && bot
                && item.base.usable_by(h.class)
                && item.wearable_at(h.level)
                && better
            {
                if let Some(old) = h.gear.put(slot, item) {
                    h.pack.items.push(old);
                }
                h.refresh();
                worn = true;
            } else {
                h.pack.items.push(item);
            }
        });
        self.clamp_pools(to);
        let taker = self.name_of(to);
        self.note(id, format!("You gave {name} to {taker}{}.", if worn { ", who put it on" } else { "" }));
        self.note(to, format!("{giver} gave you {name}."));
    }

    /// `id`'s companion `to`, wherever it stands, looks over item `i` of
    /// the basket they share. It puts it on if it beats what it wears
    /// there, and what it takes off goes in the gift's place; else the
    /// item stays.
    fn offer_companion(&mut self, id: ActorId, i: usize, to: ActorId) {
        let Some(item) = self.actors.get(&id).and_then(Actor::hero).and_then(|h| h.pack.items.get(i)).cloned() else {
            return;
        };
        let Some(c) = self.actors.get(&to).and_then(Actor::hero) else {
            return;
        };
        let slot = match item.base.slot() {
            // An empty finger first, else the weaker ring.
            Some(Slot::Ring1) => [Slot::Ring1, Slot::Ring2]
                .into_iter()
                .min_by_key(|s| c.gear.get(*s).map(|r| (r.level, r.grade))),
            s => s.filter(|s| *s != Slot::OffHand),
        };
        let wear = slot.filter(|s| {
            item.base.usable_by(c.class) && item.wearable_at(c.level) && c.gear.get(*s).is_none_or(|old| item.level > old.level || item.grade > old.grade)
        });
        let (name, taker) = (item.name(), self.name_of(to));
        let Some(slot) = wear else {
            return self.note(id, format!("{taker} has no use for {name}."));
        };
        let mut off = None;
        self.with_hero(to, |h| {
            off = h.gear.put(slot, item);
            h.refresh();
        });
        self.clamp_pools(to);
        self.with_hero(id, |h| match off {
            Some(old) => h.pack.items[i] = old,
            None => {
                h.pack.items.remove(i);
            }
        });
        self.note(id, format!("{taker} put on {name}."));
    }

    fn buy(&mut self, id: ActorId, ware: Ware) {
        let Some(pos) = self.actors.get(&id).map(|a| a.body.pos) else {
            return;
        };
        let Some(town) = self.in_town(pos) else {
            return self.note(id, "Buy from the merchant in town.");
        };
        let level = (1 + 2 * town).min(u16::from(MAX_LEVEL)) as u8;
        let (price, what) = match ware {
            Ware::Potion(p) => (p.price(), p.name().to_string()),
            Ware::Item(b) => {
                if !b.made() {
                    return self.note(id, format!("No merchant sells a {}.", b.name()));
                }
                if b.recipe().mechanic_only {
                    return self.note(id, "Only a mechanic can forge that.");
                }
                (Item::plain(b, level).value() * 3, b.name().to_string())
            }
        };
        let mut msg = format!("Bought {what} for {price} gold.");
        self.with_hero(id, |h| {
            if h.pack.gold < price {
                msg = "Not enough gold.".into();
                return;
            }
            let ok = match ware {
                Ware::Potion(p) => h.pack.add_potion(p, 1),
                Ware::Item(b) => h.pack.add_item(Item::plain(b, level), h.slots()),
            };
            if ok {
                h.pack.gold -= price;
            } else {
                msg = "You can't carry any more.".into();
            }
        });
        self.note(id, msg);
    }

    fn use_prop(&mut self, id: ActorId, key: ChunkKey, index: u16) {
        let Some(pos) = self.actors.get(&id).map(|a| a.body.pos) else {
            return;
        };
        let Some(prop) = self.map.as_ref().and_then(|m| m.prop(key, index)).copied() else {
            return;
        };
        if prop.pos.distance(pos) > 3.5 {
            return;
        }
        if self.opened.get(&(key, index)).is_some_and(|until| *until > self.now) {
            return self.note(id, "Nothing left here.");
        }
        let class = self.actors.get(&id).and_then(Actor::hero).map(|h| h.class);
        let level = self.map().route.level_at(prop.pos);
        match prop.kind {
            PropKind::Chest => {
                self.opened.insert((key, index), u32::MAX);
                self.opened_now.push((key, index));
                let gold = Goods::Gold(u32::from(level) * self.rng.range(8.0, 20.0) as u32);
                self.drop_loot(prop.pos, gold);
                let goods = self.random_item(level.saturating_add(1), 0.35);
                self.drop_loot(prop.pos, goods);
                if self.rng.chance(0.6) {
                    let p = if self.rng.chance(0.25) { Potion::Revive } else { Potion::Health };
                    self.drop_loot(prop.pos, Goods::Potion(p));
                }
            }
            PropKind::Ore(_) | PropKind::Log if class == Some(Class::Mechanic) => {
                let m = match prop.kind {
                    PropKind::Ore(m) => m,
                    _ => crate::item::Material::Wood,
                };
                let n = 1 + self.rng.below(3) as u16;
                self.opened.insert((key, index), self.now + REGROW_TICKS);
                self.opened_now.push((key, index));
                self.with_hero(id, |h| h.pack.add_material(m, n));
                self.note(id, format!("Gathered {n} {}.", m.name()));
            }
            PropKind::Ore(_) | PropKind::Log => {
                self.note(id, "Only a mechanic can gather this.");
            }
            PropKind::Shrine => {
                self.opened.insert((key, index), self.now + REGROW_TICKS);
                self.opened_now.push((key, index));
                let until = self.now + 3 * 60 * TICK_HZ;
                let party = self.party_of_hero(id).map(|l| self.party_heroes(l)).unwrap_or_default();
                for who in party {
                    if let Some(a) = self.actors.get_mut(&who)
                        && a.body.pos.distance(pos) < 30.0
                    {
                        a.bless_until = until;
                        a.hp = a.max_hp();
                        a.blood = a.max_blood();
                    }
                }
                self.note(id, "The shrine blesses your party: +15% damage for three minutes.");
            }
            _ => {}
        }
    }

    fn recruit(&mut self, id: ActorId, who: ActorId) {
        let Some(me) = self.actors.get(&id) else {
            return;
        };
        let (pos, my_level, gold) = (me.body.pos, me.level(), me.hero().map_or(0, |h| h.pack.gold));
        let Some(them) = self.actors.get(&who) else {
            return;
        };
        let Some(th) = them.hero() else {
            return;
        };
        if th.human || th.owner.is_some() || th.ward_of.is_some() || !them.alive() || them.body.pos.distance(pos) > 4.0 {
            return;
        }
        let (name, class, level, home) = (th.name, th.class, them.level(), th.home);
        let label = format!("{} the {}", crate::world::hero_name(name), class.name());
        if level > my_level.saturating_add(3) {
            return self.note(
                id,
                format!("{label} won't follow someone so green. Come back at level {}.", level.saturating_sub(3)),
            );
        }
        let leader = self.party_of(id).unwrap_or(id);
        if self.party_size(leader) >= MAX_PARTY {
            return self.note(id, format!("Your party is full ({MAX_PARTY})."));
        }
        if self.companions_of(id).len() >= MAX_COMPANIONS {
            return self.note(id, format!("You can lead at most {MAX_COMPANIONS} companions."));
        }
        let fee = recruit_fee(level, my_level);
        if gold < fee {
            return self.note(id, format!("{label} asks {fee} gold to join you."));
        }
        let slot = self.companions_of(id).len() as u8;
        self.with_hero(id, |h| h.pack.gold -= fee);
        if let Some(h) = self.actors.get_mut(&who).and_then(Actor::hero_mut) {
            h.owner = Some(id);
            h.home = None;
            h.brain.slot = slot;
        }
        if let Some(home) = home {
            self.taken.insert(home);
            for list in self.awake.values_mut() {
                list.retain(|x| *x != who);
            }
        }
        self.note(id, format!("{label} joins you for {fee} gold."));
    }

    /// `id` asks to go to `to`. Within one party it just goes; else
    /// `to`'s leader decides.
    fn ask(&mut self, id: ActorId, to: ActorId, way: Way) {
        if !self.reachable(id, to) {
            return self.note(id, "You can't reach that player now.");
        }
        let (Some(mine), Some(leader)) = (self.party_of(id), self.party_of(to)) else {
            return;
        };
        if mine == leader {
            return self.go_to(id, to, way);
        }
        if let Some(p) = self.parties.get_mut(&leader) {
            p.requests.insert(id, (to, way));
        }
        let (me, them, lead) = (self.name_of(id), self.name_of(to), self.name_of(leader));
        let how = match way {
            Way::Run => "run",
            Way::Teleport => "teleport",
        };
        let whom = if to == leader { "you".to_string() } else { them };
        self.note(leader, format!("{me} asks to join your party and {how} to {whom}."));
        self.note(id, format!("You asked {lead} to let you into their party."));
    }

    fn decide(&mut self, id: ActorId, who: ActorId, accept: bool) {
        let asked = self.parties.get_mut(&id).and_then(|p| p.requests.remove(&who));
        let Some((to, way)) = asked else { return };
        if !self.humans.contains_key(&who) {
            return;
        }
        let lead = self.name_of(id);
        if !accept {
            return self.note(who, format!("{lead} turned down your request."));
        }
        let joining = 1 + self.companions_of(who).len();
        if self.party_size(id) + joining > MAX_PARTY {
            self.note(id, format!("No room: a party holds {MAX_PARTY}."));
            return self.note(who, format!("{lead}'s party is full."));
        }
        self.leave_party(who);
        self.parties.remove(&who);
        if let Some(p) = self.parties.get_mut(&id) {
            p.players.push(who);
        }
        self.note(who, format!("You joined {lead}'s party."));
        // `to` may have left the party since; then go to the leader.
        let to = if self.party_of(to) == Some(id) { to } else { id };
        self.go_to(who, to, way);
    }

    fn forge(&mut self, id: ActorId, base: Base, material: crate::item::Material, timing: [u8; 3]) {
        let Some(me) = self.actors.get(&id) else {
            return;
        };
        let Some(h) = me.hero() else { return };
        if h.class != Class::Mechanic {
            return self.note(id, "Only a mechanic can forge.");
        }
        if !base.made() {
            return self.note(id, format!("No anvil makes a {}.", base.name()));
        }
        if self.in_town(me.body.pos).is_none() {
            return self.note(id, "Forge at the anvil in town.");
        }
        let cost = base.recipe().cost(material);
        if let Some((m, n)) = cost.short(&h.pack) {
            return self.note(id, format!("Needs {n} {}.", m.name()));
        }
        if h.pack.items.len() >= h.slots() {
            return self.note(id, "Your backpack is full.");
        }
        let strikes = timing.iter().map(|t| f32::from((*t).min(100))).sum::<f32>() / 300.0;
        let craft = (f32::from(h.derived.attrs.dex) + f32::from(h.derived.attrs.spi)) / 120.0;
        let skill = strikes * 0.7 + craft.min(1.0) * 0.3;
        let level = h.level;
        let item = crate::item::forge(&mut self.rng, base, material, level, skill);
        let name = item.name();
        self.with_hero(id, |h| {
            h.pack.pay(&cost);
            h.pack.add_item(item, h.slots());
        });
        self.note(id, format!("You forged a {name}."));
    }

    fn enhance(&mut self, id: ActorId, at: crate::item::ItemAt) {
        let Some(me) = self.actors.get(&id) else {
            return;
        };
        let Some(h) = me.hero() else { return };
        if h.class != Class::Mechanic {
            return self.note(id, "Only a mechanic can enhance.");
        }
        if self.in_town(me.body.pos).is_none() {
            return self.note(id, "Enhance at the anvil in town.");
        }
        let Some(item) = h.item(at) else { return };
        let Some(cost) = item.enhancement() else {
            return if item.base.is_weapon() {
                self.note(id, format!("{} is as strong as it gets.", item.name()))
            } else {
                self.note(id, "Only weapons take enhancement.")
            };
        };
        if let Some((m, n)) = cost.short(&h.pack) {
            return self.note(id, format!("Needs {n} {}.", m.name()));
        }
        if h.pack.gold < cost.gold {
            return self.note(id, format!("Needs {} gold.", cost.gold));
        }
        let mut name = String::new();
        self.with_hero(id, |h| {
            h.pack.pay(&cost);
            if let Some(item) = h.item_mut(at) {
                item.plus += 1;
                name = item.name();
            }
            h.refresh();
        });
        self.note(id, format!("The anvil rings. Your weapon is now {name}."));
    }

    // ---- life and death -------------------------------------------------------

    pub(crate) fn revive(&mut self, who: ActorId, share: f32) {
        let now = self.now;
        if let Some(a) = self.actors.get_mut(&who)
            && !a.alive()
        {
            a.status = Status::Alive;
            a.hp = ((a.max_hp() as f32 * share) as u32).max(1);
            a.hurt_at = now;
            let pos = a.body.pos;
            self.events.push((pos, Event::Revived { who }));
        }
    }

    /// Back to the hero's saved town, whole, a little poorer.
    pub(crate) fn respawn(&mut self, who: ActorId) {
        let Some(a) = self.actors.get(&who) else {
            return;
        };
        let Some(h) = a.hero() else { return };
        let town = h.saved_town;
        let human = h.human;
        let mut lost = 0;
        if let Some(a) = self.actors.get_mut(&who) {
            a.status = Status::Alive;
            a.hp = a.max_hp();
            a.blood = a.max_blood();
            if let Some(h) = a.hero_mut()
                && human
            {
                lost = h.pack.gold / 10;
                h.pack.gold -= lost;
            }
        }
        let pos = self.bring_to_town(who, town);
        self.events.push((pos, Event::Respawned { who }));
        if human {
            self.note(who, format!("You wake in town {}. You lost {lost} gold.", town + 1));
            for c in self.companions_of(who) {
                if let Some(a) = self.actors.get_mut(&c) {
                    a.status = Status::Alive;
                    a.hp = a.max_hp();
                    a.blood = a.max_blood();
                }
            }
        }
    }

    /// From an open town's waystone to another town whose gate stands open.
    fn travel(&mut self, id: ActorId, pos: Vec2, to: u16) {
        let Some(here) = self.in_town(pos) else {
            return self.note(id, "Travel from a town's waystone.");
        };
        let map = self.map();
        if usize::from(to) >= map.route.towns.len() || !map.gate_open(to) {
            return self.note(id, format!("The road to town {} is still shut.", to + 1));
        }
        if to == here {
            return;
        }
        let pos = self.bring_to_town(id, to);
        self.events.push((pos, Event::Respawned { who: id }));
        self.note(id, format!("You travel to town {}.", to + 1));
        self.fail_errand(id, "You left the road by waystone.");
    }

    /// In an open town, `id` becomes a `class` of the same level: its
    /// attributes start over from that class's, every earned point back to
    /// spend. Worn gear the class can't use goes to the pack, and an empty
    /// hand takes up a weapon from the pack, or the class's starting one.
    fn retrain(&mut self, id: ActorId, pos: Vec2, class: Class) {
        if self.in_town(pos).is_none() {
            return self.note(id, "Change class in a town.");
        }
        let mut said = None;
        self.with_hero(id, |h| {
            if h.class == class {
                return;
            }
            let unfit: Vec<Slot> = h.gear.iter().filter(|(_, i)| !i.base.usable_by(class)).map(|(s, _)| *s).collect();
            if h.pack.items.len() + unfit.len() > h.slots() {
                said = Some(format!("Make room in your pack for {} worn items first.", unfit.len()));
                return;
            }
            for s in unfit {
                if let Some(item) = h.gear.take(s) {
                    h.pack.items.push(item);
                }
            }
            // An empty hand takes up the mightiest weapon in the pack the
            // class can use, or else the class's starting one.
            if h.gear.get(Slot::MainHand).is_none() {
                let packed = (0..h.pack.items.len())
                    .filter(|&i| h.pack.items[i].base.is_weapon() && h.pack.items[i].base.usable_by(class))
                    .max_by_key(|&i| h.pack.items[i].glow());
                let weapon = match packed {
                    Some(i) => Some(h.pack.items.remove(i)),
                    None => crate::item::starter(class).take(Slot::MainHand),
                };
                if let Some(weapon) = weapon {
                    h.gear.put(Slot::MainHand, weapon);
                }
            }
            let gained = u16::from(h.level) - 1;
            h.class = class;
            h.base = class.base().plus(class.growth(), gained);
            h.points = gained * POINTS_PER_LEVEL;
            h.refresh();
            said = Some(format!("You are now a {}. Spend your {} points in the Hero panel (I).", class.name(), h.points));
        });
        if let Some(text) = said {
            self.note(id, text);
        }
        if let Some(a) = self.actors.get_mut(&id) {
            a.hp = a.hp.min(a.max_hp());
            a.blood = a.blood.min(a.max_blood());
        }
    }

    /// Stands `who` 2 to 5 meters round town `town`'s centre, its companions
    /// beside it.
    fn bring_to_town(&mut self, who: ActorId, town: u16) -> Vec2 {
        let center = self.map().route.towns.get(usize::from(town)).copied().unwrap_or(Vec2::ZERO);
        let angle = self.rng.range(0.0, std::f32::consts::TAU);
        let pos = center + facing(angle) * self.rng.range(2.0, 5.0);
        self.place(who, pos);
        for c in self.companions_of(who) {
            self.place(c, pos + Vec2::new(1.5, 0.0));
        }
        pos
    }

    pub(crate) fn drop_loot(&mut self, at: Vec2, goods: Goods) {
        let id = self.next_loot;
        self.next_loot = self.next_loot.wrapping_add(1).max(1);
        let pos = at + Vec2::new(self.rng.range(-1.2, 1.2), self.rng.range(-1.2, 1.2));
        self.loot.insert(
            id,
            Loot {
                pos,
                goods,
                until: self.now + LOOT_TICKS,
            },
        );
    }

    /// An item with chance `p`, else a little gold.
    pub(crate) fn random_item(&mut self, level: u8, p: f32) -> Goods {
        if !self.rng.chance(p) {
            return Goods::Gold(u32::from(level) * (2 + self.rng.below(5) as u32));
        }
        let bases: Vec<Base> = crate::item::Base::ALL
            .iter()
            .copied()
            .filter(|b| b.made() && !b.recipe().mechanic_only)
            .collect();
        let base = bases[self.rng.below(bases.len())];
        let r = self.rng.unit();
        let grade = match r {
            r if r < 0.25 => crate::item::Grade::Crude,
            r if r < 0.78 => crate::item::Grade::Mundane,
            r if r < 0.92 => crate::item::Grade::Fine,
            r if r < 0.99 => crate::item::Grade::Superior,
            _ => crate::item::Grade::Spirit,
        };
        Goods::Item(Item::roll(&mut self.rng, base, level, grade))
    }

    /// `xp` to every hero of `killer`'s party within reach of `at`.
    pub(crate) fn award(&mut self, killer: ActorId, at: Vec2, xp: u32) {
        let Some(leader) = self.party_of_hero(killer) else {
            return;
        };
        for who in self.party_heroes(leader) {
            let Some(a) = self.actors.get_mut(&who) else {
                continue;
            };
            if a.body.pos.distance(at) > 45.0 {
                continue;
            }
            let pos = a.body.pos;
            let Some(h) = a.hero_mut() else { continue };
            h.xp = h.xp.saturating_add(xp);
            let mut up = None;
            while h.level < MAX_LEVEL && h.xp >= xp_to_next(h.level) {
                h.xp -= xp_to_next(h.level);
                h.level += 1;
                h.base = h.base.plus(h.class.growth(), 1);
                h.points += POINTS_PER_LEVEL;
                if !h.human {
                    for _ in 0..h.points {
                        let at = bot_attr(h.class, &h.base);
                        *h.base.get_mut(at) += 1;
                    }
                    h.points = 0;
                }
                up = Some(h.level);
            }
            if h.level >= MAX_LEVEL {
                h.xp = 0;
            }
            if let Some(level) = up {
                h.refresh();
                a.hp = a.max_hp();
                a.blood = a.max_blood();
                self.events.push((pos, Event::LevelUp { who, level }));
            }
        }
    }

    // ---- the tick -------------------------------------------------------------

    pub fn tick(&mut self) -> Step {
        self.now += 1;
        self.events.clear();
        for a in self.actors.values_mut() {
            a.pulse = 0;
        }
        self.count_helpers();
        if self.map.is_none() {
            return Step::default();
        }
        self.expire();
        self.take_inputs();
        self.think_heroes();
        self.move_heroes();
        self.rush_on();
        self.hero_attacks();
        self.think_beasts();
        self.run_turrets();
        self.rain();
        self.fly();
        self.down_the_fallen();
        self.recover();
        self.pick_up();
        self.grab_props();
        self.visit_towns();
        self.run_errands();
        let mut step = Step::default();
        self.stream(&mut step);
        self.wake();
        self.publish(&mut step);
        step
    }

    fn expire(&mut self) {
        let now = self.now;
        let gone: Vec<ActorId> = self
            .humans
            .iter()
            .filter(|(_, h)| h.grace_until.is_some_and(|g| g <= now))
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            self.remove_human(id);
        }
        self.loot.retain(|_, l| l.until > now);
        let regrown: Vec<(ChunkKey, u16)> = self.opened.iter().filter(|(_, until)| **until <= now).map(|(k, _)| *k).collect();
        for k in regrown {
            self.opened.remove(&k);
        }
        self.cleared.retain(|_, until| *until > now);
        self.actors.retain(|_, a| match &a.kind {
            Kind::Turret(t) => t.until > now,
            _ => true,
        });
    }

    fn take_inputs(&mut self) {
        for (id, h) in &mut self.humans {
            let Some(a) = self.actors.get_mut(id) else {
                continue;
            };
            match h.inputs.pop_front() {
                Some(input) => {
                    h.ack = input.tick;
                    a.input = input;
                }
                None => {
                    a.input.mv = Vec2::ZERO;
                    a.input.skill = 0;
                    a.input.jump = false;
                }
            }
        }
    }

    /// Walks, climbs, and drops every hero; a long fall costs health, and
    /// so does wading in lava. Heroes passing a valley's rack take a robe.
    /// A running hero heads for its party member, `RUSH_STEPS` steps a tick.
    fn move_heroes(&mut self) {
        use crate::physics::{FALL_HURT, LAVA_BURN, Motion, SAFE_FALL, standing_in, step};
        let map = self.map.as_ref().expect("checked in tick");
        let now = self.now;
        let goals: BTreeMap<ActorId, Vec2> = self
            .actors
            .values()
            .filter_map(|a| Some((a.id, self.actors.get(&a.hero()?.rush?.to)?.body.pos)))
            .collect();
        let mut racks = Vec::new();
        for a in self.actors.values_mut() {
            let Some(h) = a.hero() else { continue };
            let motion = Motion::hero(crate::stats::BASE_SPEED * h.derived.speed, a.leap_until > now, &h.gear, h.pack.robe());
            // The downed still drop to the ground, unhurt.
            let still = Input {
                yaw: a.body.yaw,
                ..Input::default()
            };
            let goal = goals.get(&a.id).filter(|_| a.alive());
            let run = goal.map(|g| Input {
                yaw: crate::geom::yaw_toward(*g - a.body.pos),
                mv: Vec2::new(1.0, 0.0),
                ..still
            });
            let input = match (&run, a.alive()) {
                (Some(run), _) => run,
                (None, true) => &a.input,
                (None, false) => &still,
            };
            let mut body = a.body;
            let mut landed: Option<f32> = None;
            for _ in 0..if run.is_some() { RUSH_STEPS } else { 1 } {
                let (b, l) = step(body, input, motion, map);
                body = b;
                landed = match (landed, l) {
                    (Some(x), Some(y)) => Some(x.max(y)),
                    (x, y) => x.or(y),
                };
                if goal.is_some_and(|g| body.pos.distance(*g) <= RUSH_ARRIVE) {
                    break;
                }
            }
            a.body = body;
            let rack = map
                .route
                .valleys
                .values()
                .map(|v| v.rack())
                .find(|r| r.distance(body.pos) < crate::world::RACK_REACH);
            if let Kind::Hero(h) = &mut a.kind {
                if let Some(r) = rack
                    && a.status == Status::Alive
                {
                    racks.push((a.id, map.route.level_at(r), !h.at_rack));
                }
                h.at_rack = rack.is_some();
                if h.gliding != body.gliding {
                    h.gliding = body.gliding;
                    h.refresh();
                }
            }
            if !a.alive() {
                continue;
            }
            let burnt = standing_in(map, body) == Some(crate::world::Pool::Lava) && now.is_multiple_of(TICK_HZ / 2);
            let fell = landed.filter(|h| *h > SAFE_FALL);
            let hurt = match (fell, burnt) {
                (Some(fell), _) => (fell - SAFE_FALL) * FALL_HURT,
                (None, true) => LAVA_BURN / 2.0,
                (None, false) => continue,
            };
            let amount = (hurt * a.max_hp() as f32).round().max(1.0) as u32;
            a.hp = a.hp.saturating_sub(amount);
            a.hurt_at = now;
            a.pulse |= flag::HURT;
            self.events.push((
                body.pos,
                Event::Hit {
                    target: a.id,
                    amount,
                    crit: false,
                },
            ));
        }
        for (id, level, arrived) in racks {
            self.take_robe(id, level, arrived);
        }
    }

    /// Ends each run that got there, cannot go on, or is stuck: a stuck
    /// one is put behind the one it ran to.
    fn rush_on(&mut self) {
        let now = self.now;
        let runs: Vec<(ActorId, crate::actor::Rush)> = self.actors.values().filter_map(|a| Some((a.id, a.hero()?.rush?))).collect();
        for (id, r) in runs {
            let one_party = self.party_of(id).is_some() && self.party_of(id) == self.party_of(r.to);
            if !self.actors.get(&id).is_some_and(Actor::alive) || !self.reachable(id, r.to) || !one_party {
                self.end_rush(id);
                self.note(id, "You stop running.");
                continue;
            }
            let name = self.name_of(r.to);
            let d = self.actors[&id].body.pos.distance(self.actors[&r.to].body.pos);
            if d <= RUSH_ARRIVE {
                self.end_rush(id);
                self.note(id, format!("You reach {name}."));
            } else if d < r.best - 1.0 {
                self.with_hero(id, |h| h.rush = Some(crate::actor::Rush { best: d, since: now, ..r }));
            } else if now.saturating_sub(r.since) >= RUSH_STUCK {
                self.put_behind(id, r.to);
                self.end_rush(id);
                self.note(id, format!("The way is blocked, so you go straight to {name}."));
            }
        }
    }

    /// At a valley's rack, a robe of `level` for `id`, unless it already
    /// carries one as good. A full pack takes none, said once, as it
    /// `arrived`.
    fn take_robe(&mut self, id: ActorId, level: u8, arrived: bool) {
        let mut took = None;
        self.with_hero(id, |h| {
            if h.pack.robe().is_some_and(|l| l >= level) {
                return;
            }
            took = Some(h.pack.add_item(Item::plain(Base::FlyingRobe, level), h.slots()));
        });
        match took {
            Some(true) => self.note(
                id,
                format!("You take a level {level} Flying Robe from the rack. Step off any high place and it opens."),
            ),
            Some(false) if arrived => self.note(id, "Your backpack is full: no room for a Flying Robe."),
            _ => {}
        }
    }

    /// Health and blood come back slowly out of combat, and the water
    /// tires a swimming hero; poison drains a hero, and heals nothing,
    /// till it wears off; downed heroes not revived in time go back to
    /// town.
    fn recover(&mut self) {
        let now = self.now;
        let map = self.map.as_ref();
        let mut gone = Vec::new();
        for a in self.actors.values_mut() {
            match a.status {
                Status::Downed { until } => {
                    if until <= now {
                        gone.push(a.id);
                    }
                    continue;
                }
                Status::Alive => {}
            }
            if !now.is_multiple_of(TICK_HZ) {
                continue;
            }
            let (mh, mb) = (a.max_hp(), a.max_blood());
            let mut poisoned = false;
            if let Kind::Hero(h) = &mut a.kind
                && let Some(p) = h.poison
            {
                if p.until <= now {
                    h.cure();
                } else {
                    poisoned = true;
                    // Like the water, it wears a hero to 1 but downs no one.
                    a.hp = a.hp.saturating_sub((mh as f32 * p.drain()).round().max(1.0) as u32).max(1);
                }
            }
            let calm = now.saturating_sub(a.hurt_at) > 5 * TICK_HZ && !poisoned;
            // Wearing on a hero rather than wounding it: it never downs
            // one, and healing goes on through it.
            if a.hero().is_some() && map.is_some_and(|m| crate::physics::swimming(m, a.body)) {
                a.hp = a.hp.saturating_sub((mh as f32 * crate::physics::SWIM_TIRE).round().max(1.0) as u32).max(1);
            }
            if calm {
                a.hp = (a.hp + (mh / 50).max(1)).min(mh);
            }
            a.blood = (a.blood + (mb / 25).max(1)).min(mb);
        }
        for id in gone {
            self.respawn(id);
        }
    }

    /// A hero takes up loot at its feet: a player for itself, a companion
    /// for its player's basket.
    fn pick_up(&mut self) {
        let mut taken = Vec::new();
        for (&lid, l) in &self.loot {
            let reaches = |a: &&Actor| a.alive() && a.body.pos.distance(l.pos) < 1.6 && self.map().height(l.pos).is_none_or(|g| (a.body.z - g).abs() < 2.0);
            let player = self.humans.keys().filter_map(|id| self.actors.get(id)).find(reaches).map(|a| (a.id, a.id));
            let picker = player.or_else(|| {
                self.actors.values().filter(reaches).find_map(|a| {
                    let owner = a.hero()?.owner?;
                    self.actors.contains_key(&owner).then_some((a.id, owner))
                })
            });
            if let Some((finder, keeper)) = picker {
                taken.push((lid, finder, keeper));
            }
        }
        for (lid, finder, keeper) in taken {
            let Some(l) = self.loot.get(&lid) else {
                continue;
            };
            let goods = l.goods.clone();
            let mut ok = true;
            let mut what = String::new();
            self.with_hero(keeper, |h| match &goods {
                Goods::Gold(n) => {
                    h.pack.add_gold(*n);
                    what = format!("{n} gold");
                }
                Goods::Potion(p) => {
                    ok = h.pack.add_potion(*p, 1);
                    what = format!("1 {}", p.name());
                }
                Goods::Material(m, n) => {
                    h.pack.add_material(*m, *n);
                    what = format!("{n} {}", m.name());
                }
                Goods::Item(item) => {
                    ok = h.pack.add_item(item.clone(), h.slots());
                    what = format!("{} (lv {})", item.name(), item.level);
                }
            });
            if ok {
                self.loot.remove(&lid);
                let text = if finder != keeper {
                    format!("{} found {what}", self.name_of(finder))
                } else if matches!(goods, Goods::Item(_)) {
                    format!("Found {what}")
                } else {
                    format!("+{what}")
                };
                self.note(keeper, text);
            }
        }
    }

    /// A player walking into a chest opens it, and a mechanic walking into
    /// ore or a log gathers it, as `Action::Use` would.
    fn grab_props(&mut self) {
        let map = self.map();
        let mut grabs = Vec::new();
        for a in self.humans.keys().filter_map(|id| self.actors.get(id)) {
            let Some(h) = a.hero().filter(|_| a.alive()) else { continue };
            let pos = a.body.pos;
            for k in ChunkKey::of(pos).around(1) {
                let Some(c) = map.get(k) else { continue };
                for (i, p) in c.props.iter().enumerate() {
                    let i = i as u16;
                    let grabbable = match p.kind {
                        PropKind::Chest => true,
                        PropKind::Ore(_) | PropKind::Log => h.class == Class::Mechanic,
                        _ => false,
                    };
                    if grabbable && p.pos.distance(pos) < GRAB_REACH && self.opened.get(&(k, i)).is_none_or(|until| *until <= self.now) {
                        grabs.push((a.id, k, i));
                    }
                }
            }
        }
        for (id, k, i) in grabs {
            if self.opened.get(&(k, i)).is_none_or(|until| *until <= self.now) {
                self.use_prop(id, k, i);
            }
        }
    }

    /// Each player's `helpers`: its companions in the room.
    fn count_helpers(&mut self) {
        let mut helpers: BTreeMap<ActorId, u8> = BTreeMap::new();
        for h in self.actors.values().filter_map(Actor::hero) {
            if let Some(o) = h.owner {
                *helpers.entry(o).or_default() += 1;
            }
        }
        for a in self.actors.values_mut() {
            if let Kind::Hero(h) = &mut a.kind {
                h.helpers = helpers.get(&a.id).copied().unwrap_or(0);
            }
        }
    }

    fn visit_towns(&mut self) {
        let map = self.map.as_ref().expect("checked in tick");
        let mut saved = Vec::new();
        for a in self.actors.values() {
            let Some(h) = a.hero() else { continue };
            if !a.alive() {
                continue;
            }
            if let Some(t) = map.route.town_at(a.body.pos)
                && map.gate_open(t)
                && t != h.saved_town
            {
                saved.push((a.id, t, h.human, a.body.pos));
            }
        }
        for (id, town, human, pos) in saved {
            self.with_hero(id, |h| {
                h.saved_town = town;
                h.furthest = h.furthest.max(town);
            });
            if let Some(a) = self.actors.get_mut(&id) {
                a.hp = a.max_hp();
                a.blood = a.max_blood();
            }
            if human {
                self.events.push((pos, Event::Saved { who: id, town }));
                self.note(id, format!("Saved at town {}. Health and blood restored.", town + 1));
            }
        }
    }

    /// Every gate up to town `reached` open, as a joiner's record of this
    /// world says. Progress only grows.
    fn advance(&mut self, reached: u16) {
        if reached <= self.reached {
            return;
        }
        self.reached = reached;
        if let Some(map) = self.map.as_mut() {
            map.slain.extend(1..=reached);
        }
        self.actors
            .retain(|_, a| !matches!(&a.kind, Kind::Beast(b) if b.guards.is_some_and(|t| t <= reached)));
    }

    pub(crate) fn guardian_fell(&mut self, town: u16, at: Vec2) {
        if let Some(map) = self.map.as_mut() {
            map.slain.insert(town);
        }
        self.reached = self.reached.max(town);
        self.events.push((at, Event::Slain { town }));
    }

    // ---- streaming and waking ---------------------------------------------------

    fn stream(&mut self, step: &mut Step) {
        let ids: Vec<ActorId> = self.humans.keys().copied().collect();
        let mut wanted: BTreeSet<ChunkKey> = BTreeSet::new();
        for id in ids {
            let Some(pos) = self.actors.get(&id).map(|a| a.body.pos) else {
                continue;
            };
            let here = ChunkKey::of(pos);
            let near = here.around(SEND_RINGS);
            wanted.extend(near.iter().copied());
            let Some(conn) = self.humans.get(&id).and_then(|h| h.conn) else {
                continue;
            };
            let map = self.map.as_mut().expect("checked in tick");
            let mut sent = 0;
            let mut fresh = Vec::new();
            {
                let known = &self.humans.get(&id).expect("listed").known;
                for k in near {
                    if sent >= CHUNKS_PER_TICK {
                        break;
                    }
                    if !known.contains(&k) {
                        fresh.push(k);
                        sent += 1;
                    }
                }
            }
            for k in &fresh {
                let chunk = map.ensure(*k).clone();
                let opened: Vec<u16> = self.opened.range((*k, 0)..=(*k, u16::MAX)).map(|((_, i), _)| *i).collect();
                step.one(
                    conn,
                    &ServerMsg::Chunk {
                        chunk: Box::new(chunk),
                        opened,
                    },
                );
            }
            let h = self.humans.get_mut(&id).expect("listed");
            h.known.extend(fresh);
            let far: Vec<ChunkKey> = h.known.iter().filter(|k| k.ring(here) > FORGET_RINGS).copied().collect();
            for k in far {
                h.known.remove(&k);
                step.one(conn, &ServerMsg::Forget(k));
            }
        }
        // The room keeps what someone is near, and anything another
        // player has been sent and may still walk into.
        let keep: BTreeSet<ChunkKey> = self.humans.values().flat_map(|h| h.known.iter().copied()).chain(wanted).collect();
        if let Some(map) = self.map.as_mut() {
            map.retain(|k| keep.contains(&k));
        }
    }

    fn wake(&mut self) {
        let here: Vec<ChunkKey> = self
            .humans
            .keys()
            .filter_map(|id| self.actors.get(id))
            .map(|a| ChunkKey::of(a.body.pos))
            .collect();
        let mut want: BTreeSet<ChunkKey> = BTreeSet::new();
        for k in &here {
            want.extend(k.around(WAKE_RINGS));
        }
        let asleep: Vec<ChunkKey> = self.awake.keys().filter(|k| here.iter().all(|h| h.ring(**k) > SLEEP_RINGS)).copied().collect();
        for k in asleep {
            if let Some(ids) = self.awake.remove(&k) {
                for id in ids {
                    let keep = self.actors.get(&id).is_some_and(|a| a.hero().is_some_and(|h| h.owner.is_some()));
                    if !keep {
                        self.actors.remove(&id);
                    }
                }
            }
        }
        for k in want {
            if self.awake.contains_key(&k) {
                continue;
            }
            let spawns = {
                let map = self.map.as_mut().expect("checked in tick");
                map.ensure(k).spawns.clone()
            };
            let mut ids = Vec::new();
            let cleared = self.cleared.contains_key(&k);
            for (i, s) in spawns.into_iter().enumerate() {
                match s {
                    crate::world::Spawn::Pack { species, count, level, at } if !cleared => {
                        for _ in 0..count {
                            ids.push(self.spawn_beast(species, level, at, k, None));
                        }
                    }
                    crate::world::Spawn::Guardian { species, town, level, at } => {
                        if !self.map().slain.contains(&town) {
                            ids.push(self.spawn_beast(species, level, at, k, Some(town)));
                            for _ in 0..2 {
                                ids.push(self.spawn_beast(species.escort(), level.saturating_sub(1).max(1), at, k, None));
                            }
                        }
                    }
                    crate::world::Spawn::Hero {
                        class,
                        level,
                        at,
                        name,
                        female,
                    } => {
                        let home = (k, i as u8);
                        if !self.taken.contains(&home) {
                            let level = self.helper_level(level, at);
                            ids.push(self.spawn_bot(class, level, at, name, female, Some(home)));
                        }
                    }
                    crate::world::Spawn::Pack { .. } => {}
                }
            }
            self.awake.insert(k, ids);
        }
    }

    /// A town helper stands at the level of the nearest human hero, less the
    /// jitter the world gave it; a wanderer keeps the world's level.
    fn helper_level(&self, world: u8, at: Vec2) -> u8 {
        let Some(town) = self.map().route.town_at(at) else {
            return world;
        };
        let jitter = crate::world::town_level(usize::from(town)).saturating_sub(world);
        self.actors
            .values()
            .filter_map(|a| Some((a.body.pos.distance(at), a.hero().filter(|h| h.human)?.level)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(world, |(_, human)| human.saturating_sub(jitter).clamp(1, MAX_LEVEL))
    }

    pub(crate) fn spawn_beast(&mut self, species: crate::beast::Species, level: u8, at: Vec2, chunk: ChunkKey, guards: Option<u16>) -> ActorId {
        let id = self.fresh_id();
        let pos = at + Vec2::new(self.rng.range(-2.5, 2.5), self.rng.range(-2.5, 2.5));
        let mut a = Actor {
            id,
            body: Body {
                yaw: self.rng.range(0.0, std::f32::consts::TAU),
                ..Body::default()
            },
            hp: 1,
            blood: 0,
            status: Status::Alive,
            ready: 0,
            skill_ready: [0; 3],
            guard_until: 0,
            haste_until: 0,
            bless_until: 0,
            leap_until: 0,
            hurt_at: 0,
            pulse: 0,
            input: Input::default(),
            kind: Kind::Beast(crate::actor::Beast {
                species,
                level: level.max(1),
                home: pos,
                chunk,
                target: None,
                wander: None,
                wander_at: 0,
                homing: false,
                guards,
                herd: None,
            }),
        };
        a.hp = a.max_hp();
        self.actors.insert(id, a);
        self.place(id, pos);
        id
    }

    /// A beast of `chunk` died: if none are left, the chunk stays clear a while.
    pub(crate) fn beast_gone(&mut self, chunk: ChunkKey, id: ActorId) {
        let now = self.now;
        if let Some(list) = self.awake.get_mut(&chunk) {
            list.retain(|x| *x != id);
            let beasts_left = list.iter().any(|x| self.actors.get(x).is_some_and(|a| a.beast().is_some()));
            if !beasts_left {
                self.cleared.insert(chunk, now + RESPAWN_TICKS);
            }
        }
    }

    // ---- what each player hears ---------------------------------------------------

    fn roster(&self) -> (Option<ActorId>, Vec<Member>) {
        let mut members = Vec::new();
        for (id, h) in &self.humans {
            let Some(a) = self.actors.get(id) else {
                continue;
            };
            let Some(hero) = a.hero() else { continue };
            let leader = self.party_of(*id).unwrap_or(*id);
            members.push(Member {
                id: *id,
                name: h.name.clone(),
                class: hero.class,
                level: hero.level,
                owner: None,
                leader,
                online: h.conn.is_some(),
            });
            for c in self.companions_of(*id) {
                let Some(ch) = self.actors.get(&c).and_then(Actor::hero) else {
                    continue;
                };
                members.push(Member {
                    id: c,
                    name: crate::world::hero_name(ch.name).to_string(),
                    class: ch.class,
                    level: ch.level,
                    owner: Some(*id),
                    leader,
                    online: true,
                });
            }
        }
        (self.host, members)
    }

    fn party_view(&self, id: ActorId) -> Option<PartyView> {
        let leader = self.party_of(id)?;
        let p = self.parties.get(&leader)?;
        if p.players.len() <= 1 && self.companions_of(id).is_empty() && p.requests.is_empty() {
            return None;
        }
        Some(PartyView {
            leader,
            members: self.party_heroes(leader),
            requests: if leader == id {
                p.requests.iter().map(|(&who, &(to, way))| Request { who, to, way }).collect()
            } else {
                Vec::new()
            },
        })
    }

    fn sheet(&self, id: ActorId) -> Option<Sheet> {
        let h = self.actors.get(&id)?.hero()?;
        Some(Sheet {
            class: h.class,
            level: h.level,
            xp: h.xp,
            xp_next: xp_to_next(h.level),
            points: h.points,
            base: h.base,
            derived: h.derived,
            gear: h.gear.clone(),
            pack: h.pack.clone(),
            saved_town: h.saved_town,
            undo: self.undo_label(id),
            slots: h.slots() as u16,
        })
    }

    fn vitals(&self, id: ActorId) -> Option<Vitals> {
        let a = self.actors.get(&id)?;
        let now = self.now;
        let tenths = |t: u32| (t.saturating_sub(now) * 10 / TICK_HZ).min(u32::from(u16::MAX)) as u16;
        Some(Vitals {
            hp: a.hp,
            max_hp: a.max_hp(),
            blood: a.blood,
            max_blood: a.max_blood(),
            cooldowns: [tenths(a.skill_ready[0]), tenths(a.skill_ready[1]), tenths(a.skill_ready[2])],
            blessed: (a.bless_until.saturating_sub(now) / TICK_HZ).min(u32::from(u16::MAX)) as u16,
            leap: (a.leap_until.saturating_sub(now) * 10).div_ceil(TICK_HZ).min(u32::from(u16::MAX)) as u16,
            poisoned: a
                .hero()
                .and_then(|h| h.poison)
                .map_or(0, |p| p.until.saturating_sub(now).div_ceil(TICK_HZ).min(u32::from(u16::MAX)) as u16),
            downed: match a.status {
                Status::Downed { until } => Some((until.saturating_sub(now) / TICK_HZ).min(255) as u8),
                Status::Alive => None,
            },
            rush: a.hero().and_then(|h| h.rush).map(|r| r.to),
            errand: self.errand_view(id),
            offer: self.errand_offer(id),
        })
    }

    pub(crate) fn save_of(&self, id: ActorId) -> Option<CharacterSave> {
        let h = self.actors.get(&id)?.hero()?;
        let companions = self
            .companions_of(id)
            .iter()
            .filter_map(|c| self.actors.get(c)?.hero())
            .map(|c| Companion {
                name: c.name,
                class: c.class,
                female: c.female,
                level: c.level,
                gear: c.gear.clone(),
            })
            .collect();
        Some(CharacterSave {
            class: h.class,
            female: h.female,
            level: h.level,
            xp: h.xp,
            base: h.base,
            points: h.points,
            gear: h.gear.clone(),
            pack: h.pack.clone(),
            companions,
            town: h.saved_town,
            furthest: h.furthest,
            errands: h.errands,
        })
    }

    fn publish(&mut self, step: &mut Step) {
        let roster = self.roster();
        if self.roster_sent.as_ref() != Some(&roster) {
            step.all(&ServerMsg::Roster {
                host: roster.0,
                members: roster.1.clone(),
            });
            self.roster_sent = Some(roster);
        }
        let slain = self.map().slain.len();
        if slain != self.slain_sent {
            self.slain_sent = slain;
            let map = self.map();
            step.all(&ServerMsg::Progress {
                slain: map.slain.iter().copied().collect(),
            });
            step.all(&ServerMsg::World(WorldSave {
                seed: map.seed,
                reached: self.reached,
            }));
        }
        for (key, prop) in std::mem::take(&mut self.opened_now) {
            step.all(&ServerMsg::Opened { chunk: key, prop });
        }
        let notices = std::mem::take(&mut self.notices);
        let ids: Vec<ActorId> = self.humans.keys().copied().collect();
        for id in ids {
            let Some(conn) = self.humans.get(&id).and_then(|h| h.conn) else {
                continue;
            };
            for (_, text) in notices.iter().filter(|(w, _)| *w == id) {
                step.one(conn, &ServerMsg::Notice(text.clone()));
            }
            let Some(me) = self.actors.get(&id) else {
                continue;
            };
            let pos = me.body.pos;
            let party: BTreeSet<ActorId> = self.party_of(id).map(|l| self.party_heroes(l)).unwrap_or_default().into_iter().collect();
            let actors = self
                .actors
                .values()
                .filter(|a| a.body.pos.distance(pos) <= VIEW || party.contains(&a.id))
                .take(256)
                .map(|a| a.state(self.now))
                .collect();
            let flights = self
                .flights
                .iter()
                .filter(|f| f.pos.distance(pos) <= VIEW)
                .take(256)
                .map(|f| FlightView {
                    id: f.id,
                    pos: f.pos,
                    yaw: f.yaw,
                    z: f.z,
                    rise: f.rise,
                    look: f.look,
                })
                .collect();
            let loot = self
                .loot
                .iter()
                .filter(|(_, l)| l.pos.distance(pos) <= VIEW * 0.7)
                .take(128)
                .map(|(&id, l)| LootView {
                    id,
                    pos: l.pos,
                    kind: match &l.goods {
                        Goods::Gold(_) => LootKind::Gold,
                        Goods::Potion(p) => LootKind::Potion(*p),
                        Goods::Material(m, _) => LootKind::Material(*m),
                        Goods::Item(i) => LootKind::Item(i.base, i.grade),
                    },
                })
                .collect();
            // Nearby events, and every guardian's fall wherever it was.
            let events: Vec<Event> = self
                .events
                .iter()
                .filter(|(at, e)| at.distance(pos) <= VIEW || matches!(e, Event::Slain { .. }))
                .map(|(_, e)| *e)
                .take(256)
                .collect();
            let ack = self.humans.get(&id).map_or(Tick(0), |h| h.ack);
            step.one(
                conn,
                &ServerMsg::Snapshot {
                    tick: Tick(self.now),
                    ack,
                    actors,
                    flights,
                    loot,
                    events,
                    vitals: self.vitals(id),
                },
            );
            let sheet = self.sheet(id);
            let party = self.party_view(id);
            let save = self.save_of(id);
            let now = self.now;
            let h = self.humans.get_mut(&id).expect("listed");
            if sheet != h.sheet
                && let Some(s) = &sheet
            {
                step.one(conn, &ServerMsg::Sheet(Box::new(s.clone())));
                h.sheet = sheet;
            }
            if h.party.as_ref() != Some(&party) {
                step.one(conn, &ServerMsg::Party(party.clone()));
                h.party = Some(party);
            }
            if save != h.save
                && now >= h.save_due
                && let Some(s) = &save
            {
                step.one(conn, &ServerMsg::Save(Box::new(s.clone())));
                h.save = save;
                h.save_due = now + SAVE_EVERY;
            }
        }
    }
}

/// Gold a bot hero of `level` asks of a player of `mine`.
pub fn recruit_fee(level: u8, mine: u8) -> u32 {
    let base = 20 * u32::from(level);
    if level > mine { base * 2 } else { base }
}

/// Where a bot spends its next point.
fn bot_attr(class: Class, a: &crate::stats::Attributes) -> Attr {
    let main = match class {
        Class::Fighter => Attr::Strength,
        Class::Healer => Attr::Spirit,
        Class::Archer => Attr::Dexterity,
        Class::Mechanic => Attr::Dexterity,
    };
    if a.vit * 2 < a.get(main) { Attr::Vitality } else { main }
}

fn companion_save(c: &Companion) -> CharacterSave {
    let mut s = CharacterSave::new(c.class, c.female);
    s.level = c.level;
    let lvl = u16::from(c.level.max(1)) - 1;
    s.base = c.class.base().plus(c.class.growth(), lvl);
    for _ in 0..lvl * POINTS_PER_LEVEL {
        let a = bot_attr(c.class, &s.base);
        *s.base.get_mut(a) += 1;
    }
    s.gear = c.gear.clone();
    s.pack = crate::item::Pack {
        potions: BTreeMap::new(),
        gold: 0,
        ..Default::default()
    };
    s
}

#[cfg(test)]
mod tests;
mod undo;

impl lightrooms::Game for Room {
    type Frame = Frame;
    type Error = WireError;
    const MAX_CLIENT_FRAME: usize = crate::wire::MAX_CLIENT_FRAME;

    fn new(seed: u64) -> Room {
        Room::new(seed)
    }

    fn join(&mut self, conn: ConnId, hello: &[u8]) -> Result<Step, WireError> {
        Room::join(self, conn, hello)
    }

    fn frame(&mut self, conn: ConnId, bytes: &[u8]) -> Result<Step, WireError> {
        Room::frame(self, conn, bytes)
    }

    fn leave(&mut self, conn: ConnId) -> Step {
        Room::leave(self, conn)
    }

    fn tick(&mut self) -> Step {
        Room::tick(self)
    }

    fn summary(&self) -> lightrooms::rooms::Summary {
        Room::summary(self)
    }

    fn is_empty(&self) -> bool {
        Room::is_empty(self)
    }

    fn full() -> Frame {
        crate::rooms::full()
    }
}
