//! The client half of the protocol.
//!
//! One `Replica` per connection. It holds what the room last said, the
//! chunks it was sent, predicts your hero, and interpolates everyone else.
//! The shell forwards bytes, calls `input` once per 50 ms client tick, and
//! reads `view`. Inputs go out `INPUT_BUNDLE` ticks to a frame.
//!
//! Prediction: every unacked `Input` stays in `pending`. On each snapshot
//! your hero restarts from the room's position and replays `pending`
//! through `physics::step`, the function the room runs.
//!
//! Rest: a tick that would change nothing is not sent. A room with no
//! input keeps your yaw and attack and stands you still, which is the
//! same tick.

use std::collections::{BTreeSet, VecDeque};

use crate::geom::Vec2;
use crate::model::{
    ActorId, ActorState, Body, Event, FlightView, INPUT_BUNDLE, Input, LootView, Member,
    PartyView, Sheet, TICK_HZ, Tick, Vitals,
};
use crate::physics::{self, Motion};
use crate::save::{CharacterSave, WorldSave};
use crate::stats::BASE_SPEED;
use crate::wire::{self, Action, ClientMsg, Frame, NewHero, ServerMsg, WireError};
use crate::world::{ChunkKey, Map};

const TICK_MS: f64 = 1000.0 / TICK_HZ as f64;
/// Other actors render this far behind the newest snapshot.
const INTERP_MS: f64 = 100.0;
const KEPT_SNAPSHOTS: usize = 10;
const MAX_PENDING: usize = 64;
const CLOCK_SNAP_MS: f64 = 250.0;
/// Chunks a replica holds at most; the farthest go first.
const MAX_CHUNKS: usize = 200;
const MAX_QUEUE: usize = 256;

#[derive(Debug)]
struct Snap {
    tick: Tick,
    actors: Vec<ActorState>,
    flights: Vec<FlightView>,
    loot: Vec<LootView>,
}

/// What the HUD and renderer read for one frame.
#[derive(Debug)]
pub struct ViewState<'a> {
    pub you: ActorId,
    pub host: Option<ActorId>,
    /// Your hero, predicted.
    pub me: Option<ActorState>,
    /// Everyone else in view, interpolated.
    pub others: Vec<ActorState>,
    pub flights: Vec<FlightView>,
    pub loot: &'a [LootView],
    pub map: &'a Map,
    pub towns: &'a [Vec2],
    pub roster: &'a [Member],
    pub party: Option<&'a PartyView>,
    pub sheet: Option<&'a Sheet>,
    pub vitals: Option<Vitals>,
    pub opened: &'a BTreeSet<(ChunkKey, u16)>,
}

impl ViewState<'_> {
    /// A roster member's name, or a bot's or beast's.
    pub fn name_of(&self, a: &ActorState) -> String {
        if let Some(m) = self.roster.iter().find(|m| m.id == a.id) {
            return m.name.clone();
        }
        match a.look {
            crate::model::Look::Beast(s) => s.name().to_string(),
            crate::model::Look::Hero { .. } => crate::world::hero_name(a.name).to_string(),
            crate::model::Look::Turret => "Turret".into(),
        }
    }

    pub fn is_host(&self) -> bool {
        self.host == Some(self.you)
    }

    pub fn actor(&self, id: ActorId) -> Option<&ActorState> {
        self.me
            .as_ref()
            .filter(|m| m.id == id)
            .or_else(|| self.others.iter().find(|a| a.id == id))
    }
}

#[derive(Debug)]
pub struct Replica {
    you: ActorId,
    host: Option<ActorId>,
    map: Map,
    towns: Vec<Vec2>,
    roster: Vec<Member>,
    party: Option<PartyView>,
    sheet: Option<Sheet>,
    vitals: Option<Vitals>,
    snapshots: VecDeque<Snap>,
    pending: VecDeque<Input>,
    /// The last input sent or to be sent; what a resting room holds.
    last: Option<Input>,
    outbox: Vec<Input>,
    next_input: u32,
    predicted: Option<Body>,
    clock: Option<f64>,
    opened: BTreeSet<(ChunkKey, u16)>,
    events: Vec<Event>,
    notices: Vec<String>,
    save: Option<CharacterSave>,
    world: Option<WorldSave>,
    replaced: bool,
}

impl Replica {
    /// The first frame on every socket.
    pub fn hello(
        name: &str,
        hero: NewHero,
        save: Option<CharacterSave>,
        world: Option<WorldSave>,
        resume: Option<ActorId>,
    ) -> Frame {
        wire::frame(&ClientMsg::Hello {
            name: name.to_owned(),
            hero,
            save,
            world,
            resume,
        })
    }

    pub fn act(action: Action) -> Frame {
        wire::frame(&ClientMsg::Act(action))
    }

    pub fn leave() -> Frame {
        wire::frame(&ClientMsg::Leave)
    }

    /// Builds a replica from the room's first frame, which is `Welcome`.
    pub fn new(welcome: &[u8]) -> Result<Replica, WireError> {
        let ServerMsg::Welcome {
            you, host, seed, ..
        } = wire::decode_server(welcome)?
        else {
            return Err(WireError::Unexpected);
        };
        let map = Map::new(seed);
        let towns = map.route.towns.clone();
        Ok(Replica {
            you,
            host,
            map,
            towns,
            roster: Vec::new(),
            party: None,
            sheet: None,
            vitals: None,
            snapshots: VecDeque::new(),
            pending: VecDeque::new(),
            last: None,
            outbox: Vec::new(),
            next_input: 1,
            predicted: None,
            clock: None,
            opened: BTreeSet::new(),
            events: Vec::new(),
            notices: Vec::new(),
            save: None,
            world: None,
            replaced: false,
        })
    }

    pub fn you(&self) -> ActorId {
        self.you
    }

    /// A newer socket took this player over.
    pub fn replaced(&self) -> bool {
        self.replaced
    }

    /// Applies one frame from the room.
    pub fn receive(&mut self, bytes: &[u8], now_ms: f64) -> Result<(), WireError> {
        match wire::decode_server(bytes)? {
            ServerMsg::Welcome { .. } | ServerMsg::Full => return Err(WireError::Unexpected),
            ServerMsg::Refused(why) => self.push_notice(why),
            ServerMsg::Towns(t) => self.towns = t,
            ServerMsg::Roster { host, members } => {
                self.host = host;
                self.roster = members;
            }
            ServerMsg::Chunk { chunk, opened } => {
                let key = chunk.key;
                for i in opened {
                    self.opened.insert((key, i));
                }
                self.map.insert(*chunk);
                self.trim_chunks();
            }
            ServerMsg::Forget(key) => {
                self.map.remove(key);
                self.opened.retain(|(k, _)| *k != key);
            }
            ServerMsg::Progress { slain } => {
                self.map.slain = slain.into_iter().collect();
            }
            ServerMsg::Opened { chunk, prop } => {
                if self.map.get(chunk).is_some() {
                    self.opened.insert((chunk, prop));
                }
            }
            ServerMsg::Snapshot {
                tick,
                ack,
                actors,
                flights,
                loot,
                events,
                vitals,
            } => {
                self.observe_clock(tick, now_ms);
                self.vitals = vitals;
                for e in events {
                    if self.events.len() < MAX_QUEUE {
                        self.events.push(e);
                    }
                }
                self.reconcile(ack, &actors);
                self.snapshots.push_back(Snap {
                    tick,
                    actors,
                    flights,
                    loot,
                });
                if self.snapshots.len() > KEPT_SNAPSHOTS {
                    self.snapshots.pop_front();
                }
            }
            ServerMsg::Sheet(s) => self.sheet = Some(*s),
            ServerMsg::Party(p) => self.party = p,
            ServerMsg::Notice(text) => self.push_notice(text),
            ServerMsg::Save(s) => self.save = Some(*s),
            ServerMsg::World(w) => self.world = Some(w),
            ServerMsg::Replaced => self.replaced = true,
        }
        Ok(())
    }

    fn push_notice(&mut self, text: String) {
        if self.notices.len() < MAX_QUEUE {
            self.notices.push(text);
        }
    }

    fn trim_chunks(&mut self) {
        if self.map.len() <= MAX_CHUNKS {
            return;
        }
        let here = self
            .predicted
            .map_or(ChunkKey::new(0, 0), |b| ChunkKey::of(b.pos));
        let mut keys: Vec<ChunkKey> = self.map.chunks().map(|c| c.key).collect();
        keys.sort_by_key(|k| std::cmp::Reverse(k.ring(here)));
        for k in keys.into_iter().take(self.map.len() - MAX_CHUNKS) {
            self.map.remove(k);
        }
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    pub fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    /// The newest save the room sent, once.
    pub fn take_save(&mut self) -> Option<CharacterSave> {
        self.save.take()
    }

    pub fn take_world(&mut self) -> Option<WorldSave> {
        self.world.take()
    }

    fn me_state(&self) -> Option<&ActorState> {
        self.snapshots
            .back()?
            .actors
            .iter()
            .find(|a| a.id == self.you)
    }

    /// How your hero moves, as the room reckons it.
    fn motion(&self) -> Motion {
        let s = self.sheet.as_ref().map_or(1.0, |s| s.derived.speed);
        let leaping = self.vitals.is_some_and(|v| v.leap > 0);
        let robe = self.sheet.as_ref().and_then(|s| s.pack.robe());
        let bare = crate::item::Equipment::default();
        let gear = self.sheet.as_ref().map_or(&bare, |s| &s.gear);
        Motion::hero(BASE_SPEED * s, leaping, gear, robe)
    }

    /// One client tick of intent. Moves the prediction and returns a
    /// frame when one is due: a full bundle, or the first tick at rest.
    /// `None` while you have no hero.
    pub fn input(&mut self, mv: Vec2, yaw: f32, attack: bool, skill: u8, jump: bool) -> Option<Frame> {
        let before = self.predicted?;
        let input = Input {
            tick: Tick(self.next_input),
            mv,
            yaw,
            attack,
            skill,
            jump,
        }
        .clamped();
        // The room steers a running hero; there is nothing to predict.
        let up = self.me_state().is_some_and(|me| !me.downed() && !me.rushing());
        let after = if up {
            physics::step(before, &input, self.motion(), &self.map).0
        } else {
            before
        };
        self.predicted = Some(after);
        // Comparing bodies, not reading vz or footing, also catches a fall,
        // a slide, or a shove still playing out.
        let rest = self.last.is_some_and(|last| {
            input.mv == Vec2::ZERO
                && input.skill == 0
                && !input.jump
                && input.yaw == last.yaw
                && input.attack == last.attack
        }) && after == before;
        if rest {
            return (!self.outbox.is_empty()).then(|| self.send());
        }
        self.next_input += 1;
        self.last = Some(input);
        if self.pending.len() == MAX_PENDING {
            self.pending.pop_front();
        }
        self.pending.push_back(input);
        self.outbox.push(input);
        (self.outbox.len() == INPUT_BUNDLE).then(|| self.send())
    }

    fn send(&mut self) -> Frame {
        wire::frame(&ClientMsg::Inputs(std::mem::take(&mut self.outbox)))
    }

    fn reconcile(&mut self, ack: Tick, actors: &[ActorState]) {
        while self.pending.front().is_some_and(|i| i.tick <= ack) {
            self.pending.pop_front();
        }
        let Some(server) = actors.iter().find(|a| a.id == self.you) else {
            self.predicted = None;
            return;
        };
        let mut body = server.body;
        if !server.downed() && !server.rushing() {
            let motion = self.motion();
            for input in &self.pending {
                body = physics::step(body, input, motion, &self.map).0;
            }
        }
        self.predicted = Some(body);
    }

    fn observe_clock(&mut self, tick: Tick, now_ms: f64) {
        let sample = now_ms - f64::from(tick.0) * TICK_MS;
        self.clock = Some(match self.clock {
            Some(c) if (sample - c).abs() < CLOCK_SNAP_MS => c + (sample - c) * 0.1,
            _ => sample,
        });
    }

    fn server_ticks(&self, now_ms: f64) -> f64 {
        match (self.clock, self.snapshots.back()) {
            (Some(c), _) => (now_ms - c) / TICK_MS,
            (None, Some(s)) => f64::from(s.tick.0),
            (None, None) => 0.0,
        }
    }

    pub fn view(&self, now_ms: f64) -> ViewState<'_> {
        let at = self.server_ticks(now_ms - INTERP_MS);
        let newest = self.snapshots.back();
        // A running hero moves too fast to show tick by tick, so it is
        // interpolated like everyone else.
        let me = self.me_state().map(|s| ActorState {
            body: match s.rushing() {
                false => self.predicted.unwrap_or(s.body),
                true => self.interpolate(s, at),
            },
            ..*s
        });
        let others = newest.map_or_else(Vec::new, |s| {
            s.actors
                .iter()
                .filter(|a| a.id != self.you)
                .map(|a| ActorState {
                    body: self.interpolate(a, at),
                    ..*a
                })
                .collect()
        });
        ViewState {
            you: self.you,
            host: self.host,
            me,
            others,
            flights: self.flights(at),
            loot: newest.map_or(&[], |s| s.loot.as_slice()),
            map: &self.map,
            towns: &self.towns,
            roster: &self.roster,
            party: self.party.as_ref(),
            sheet: self.sheet.as_ref(),
            vitals: self.vitals,
            opened: &self.opened,
        }
    }

    fn interpolate(&self, newest: &ActorState, at: f64) -> Body {
        let body_at = |s: &Snap| s.actors.iter().find(|a| a.id == newest.id).map(|a| a.body);
        let mut later: Option<(f64, Body)> = None;
        for s in self.snapshots.iter().rev() {
            let Some(body) = body_at(s) else { break };
            let t = f64::from(s.tick.0);
            if t <= at {
                return match later {
                    Some((lt, lb)) if lt > t => lerp(body, lb, ((at - t) / (lt - t)) as f32),
                    _ => body,
                };
            }
            later = Some((t, body));
        }
        later.map_or(newest.body, |(_, b)| b)
    }

    fn flights(&self, at: f64) -> Vec<FlightView> {
        let Some(base) = self
            .snapshots
            .iter()
            .rposition(|s| f64::from(s.tick.0) <= at)
        else {
            return self
                .snapshots
                .front()
                .map_or_else(Vec::new, |s| s.flights.clone());
        };
        let now = &self.snapshots[base];
        let Some(next) = self.snapshots.get(base + 1) else {
            return now.flights.clone();
        };
        let (t0, t1) = (f64::from(now.tick.0), f64::from(next.tick.0));
        let t = ((at - t0) / (t1 - t0).max(1.0)).clamp(0.0, 1.0) as f32;
        now.flights
            .iter()
            .map(|a| match next.flights.iter().find(|b| b.id == a.id) {
                Some(b) => FlightView {
                    pos: a.pos.lerp(b.pos, t),
                    z: a.z + (b.z - a.z) * t,
                    ..*a
                },
                None => *a,
            })
            .collect()
    }
}

fn lerp(a: Body, b: Body, t: f32) -> Body {
    let tau = std::f32::consts::TAU;
    let turn = (b.yaw - a.yaw).rem_euclid(tau);
    let turn = if turn > tau / 2.0 { turn - tau } else { turn };
    // A jump of metres in one tick is a respawn, not a walk.
    if a.pos.distance(b.pos) > 8.0 {
        return b;
    }
    Body {
        pos: a.pos.lerp(b.pos, t),
        yaw: a.yaw + turn * t,
        z: a.z + (b.z - a.z) * t,
        vz: b.vz,
        glide: b.glide,
        gliding: b.gliding,
    }
}
