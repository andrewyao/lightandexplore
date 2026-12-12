//! Blows, shots, skills, and what happens when health runs out.

use crate::actor::{Actor, Kind, Status, Striker, Turret};
use crate::authority::{DOWNED_TICKS, Flight, Goods, Room};
use crate::beast::Species;
use crate::geom::{Vec2, facing, yaw_toward};
use crate::item::{Impact, Material, Potion, Reach, ShotLook};
use crate::model::{ActorId, Body, Event, Input, TICK_HZ, flag};
use crate::physics::Motion;
use crate::stats::Skill;

/// Damage after defense, before a floor of 1.
pub fn mitigate(raw: f32, defense: u32) -> f32 {
    raw * 50.0 / (50.0 + defense as f32)
}

/// Shield Wall takes this share of a blow.
const GUARD_TAKES: f32 = 0.35;
/// Aim assist turns a shot toward a beast this far off the crosshair.
const ASSIST: f32 = 0.3;
/// Blows and bites reach this far up or down.
pub(crate) const REACH_HIGH: f32 = 1.8;
/// Shots leave this far over the shooter's feet.
const SHOT_HEIGHT: f32 = 1.25;

/// Each hero out on a lava or ice cave's leg draws a falling ball about
/// this often, in seconds.
const RAIN_EVERY: f32 = 3.0;
/// Falling balls land within this of the hero they fell toward.
const RAIN_SPREAD: f32 = 4.0;
/// They drop from this high over where they land...
const RAIN_HEIGHT: f32 = 16.0;
/// ...this many metres down for each metre across...
const RAIN_STEEP: f32 = 4.0;
/// ...at this many metres a second across.
const RAIN_SPEED: f32 = 3.5;
/// Their burst's reach.
const RAIN_BURST: f32 = 2.0;
/// The attack of a falling ball on a level-1 leg; it grows like a beast's.
const RAIN_ATTACK: f32 = 10.0;

/// Where a shot goes: along `yaw`, rising `rise` metres per metre.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Aim {
    pub yaw: f32,
    pub rise: f32,
}

/// The climb for a shot from `from` to meet `t` chest high.
fn rise_to(from: Body, t: &Actor) -> f32 {
    let dist = from.pos.distance(t.body.pos).max(0.1);
    let chest = t.body.z + t.height() * 0.6;
    ((chest - from.z - SHOT_HEIGHT) / dist).clamp(-2.0, 2.0)
}

impl Room {
    /// `striker` hits `target` with `power` times its attack.
    pub(crate) fn strike(&mut self, s: Striker, target: ActorId, power: f32) {
        let now = self.now;
        let roll = self.rng.unit() * 100.0;
        let spread = self.rng.range(0.85, 1.15);
        let crit_roll = self.rng.unit() * 100.0;
        let Some(t) = self.actors.get_mut(&target) else {
            return;
        };
        if !t.alive() || t.friendly() == s.hero {
            return;
        }
        let pos = t.body.pos;
        if roll < t.dodge() {
            self.events.push((pos, Event::Dodged { target }));
            return;
        }
        let crit = crit_roll < s.crit;
        let mut dmg = mitigate(s.attack as f32 * power * spread, t.defense());
        if crit {
            dmg *= 1.75;
        }
        if t.guard_until > now {
            dmg *= GUARD_TAKES;
        }
        let amount = (dmg.round() as u32).max(1);
        t.hp = t.hp.saturating_sub(amount);
        t.hurt_at = now;
        t.pulse |= flag::HURT;
        if let Kind::Hero(h) = &mut t.kind
            && s.venom > 0.0
        {
            h.bitten(s.venom, now);
        }
        if let Kind::Beast(b) = &mut t.kind
            && s.hero
        {
            // A turret's shots draw the beast to whoever set it.
            b.target.get_or_insert(s.by);
        }
        self.events.push((pos, Event::Hit { target, amount, crit }));
        if self.actors.get(&target).is_some_and(|t| t.hp == 0) {
            self.felled(target, s.by);
        }
    }

    /// `target` ran out of health.
    fn felled(&mut self, target: ActorId, by: ActorId) {
        let Some(t) = self.actors.get_mut(&target) else {
            return;
        };
        let pos = t.body.pos;
        match &t.kind {
            Kind::Hero(_) => {
                t.status = Status::Downed {
                    until: self.now + DOWNED_TICKS,
                };
                t.guard_until = 0;
                if let Kind::Hero(h) = &mut t.kind {
                    h.cure();
                }
                self.events.push((pos, Event::Downed { who: target }));
            }
            Kind::Turret(_) => {
                self.actors.remove(&target);
            }
            Kind::Beast(b) => {
                let (species, level, chunk, guards, herded) = (b.species, b.level, b.chunk, b.guards, b.herd.is_some());
                self.actors.remove(&target);
                self.events.push((pos, Event::Died { who: target }));
                // A herded deer is an errand's, not a chunk's, and its
                // death is a loss, not a kill.
                if herded {
                    return;
                }
                let killer = self
                    .actors
                    .get(&by)
                    .and_then(|a| match &a.kind {
                        Kind::Turret(t) => Some(t.owner),
                        Kind::Hero(_) => Some(by),
                        Kind::Beast(_) => None,
                    })
                    .unwrap_or(by);
                self.award(killer, pos, species.spec().xp * u32::from(level));
                self.drop_beast_loot(species, level, pos);
                self.beast_gone(chunk, target);
                if let Some(town) = guards {
                    self.guardian_fell(town, pos);
                }
            }
        }
    }

    fn drop_beast_loot(&mut self, species: Species, level: u8, at: Vec2) {
        let guardian = species.is_guardian();
        if self.rng.chance(0.7) || guardian {
            let mult = if guardian { 25 } else { 1 };
            let n = u32::from(level) * (2 + self.rng.below(5) as u32) * mult;
            self.drop_loot(at, Goods::Gold(n));
        }
        if self.rng.chance(0.12) || guardian {
            let p = match self.rng.below(20) {
                0..=10 => Potion::Health,
                11..=16 => Potion::Blood,
                17..=18 => Potion::Revive,
                _ => Potion::Leap,
            };
            self.drop_loot(at, Goods::Potion(p));
        }
        if species != Species::Fox && species != Species::Spiderling && self.rng.chance(0.4) {
            // Beasts leave hide and bone; what is built of lava or ice
            // leaves the metal it is made of.
            let m = match species {
                Species::LavaGuardian | Species::LavaTitan => {
                    if self.rng.chance(0.6) {
                        Material::RedCopper
                    } else {
                        Material::BlackIron
                    }
                }
                Species::IceSoldier | Species::IceKnight => {
                    if self.rng.chance(0.6) {
                        Material::ColdCopper
                    } else {
                        Material::DarkCrystal
                    }
                }
                _ if self.rng.chance(0.6) => Material::Hide,
                _ => Material::Bone,
            };
            self.drop_loot(at, Goods::Material(m, 1));
        }
        let chance = match species {
            s if s.is_guardian() => 1.0,
            Species::DireWolf | Species::GiantSpider | Species::LavaGuardian => 0.35,
            Species::Stag | Species::SnowLeopard | Species::IceSoldier | Species::Crocodile => 0.15,
            _ => 0.08,
        };
        if self.rng.chance(chance) {
            let goods = self.random_item(level, 1.0);
            self.drop_loot(at, goods);
        }
        if guardian {
            let goods = self.random_item(level.saturating_add(2), 1.0);
            self.drop_loot(at, goods);
        }
    }

    /// Living beasts that fight heroes near `pos`, nearest first.
    pub(crate) fn foes_near(&self, pos: Vec2, reach: f32) -> Vec<(ActorId, f32)> {
        let mut out: Vec<(ActorId, f32)> = self
            .actors
            .values()
            .filter(|a| !a.friendly() && a.alive())
            .map(|a| (a.id, a.body.pos.distance(pos)))
            .filter(|(_, d)| *d <= reach)
            .collect();
        out.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        out
    }

    /// Heroes within `reach` of `pos` in `id`'s party, and the charges of
    /// its players' errands.
    pub(crate) fn allies_near(&self, id: ActorId, pos: Vec2, reach: f32) -> Vec<ActorId> {
        let party = self.party_of_hero(id).map(|l| self.party_heroes(l)).unwrap_or_else(|| vec![id]);
        let charges = self.actors.values().filter(|x| x.charge_of().is_some_and(|p| party.contains(&p))).map(|x| x.id);
        party
            .iter()
            .copied()
            .chain(charges)
            .filter(|a| self.actors.get(a).is_some_and(|x| x.body.pos.distance(pos) <= reach))
            .collect()
    }

    /// Every hero's attack button and skill keys.
    pub(crate) fn hero_attacks(&mut self) {
        let ids: Vec<ActorId> = self.actors.values().filter(|a| a.hero().is_some() && a.alive()).map(|a| a.id).collect();
        for id in ids {
            let Some(a) = self.actors.get(&id) else {
                continue;
            };
            if a.hero().is_some_and(|h| !h.armed()) {
                continue;
            }
            let input = a.input;
            if (1..=3).contains(&input.skill) {
                self.use_skill(id, usize::from(input.skill - 1));
            }
            if input.attack {
                self.basic_attack(id);
            }
        }
    }

    fn basic_attack(&mut self, id: ActorId) {
        let now = self.now;
        let Some(a) = self.actors.get_mut(&id) else {
            return;
        };
        let Some(h) = a.hero() else {
            return;
        };
        if now < a.ready {
            return;
        }
        let attack = h.gear.attack();
        let haste = h.derived.haste * if a.haste_until > now { 2.0 } else { 1.0 };
        a.ready = now + ((attack.every / haste) * TICK_HZ as f32).round().max(1.0) as u32;
        a.pulse |= flag::SWING;
        let striker = a.striker(now);
        let body = a.body;
        match attack.kind {
            Reach::Melee { range, arc } => {
                self.melee(striker, body, range, arc, attack.power);
            }
            Reach::Shot {
                range,
                speed,
                spread,
                look,
                impact,
            } => {
                let aim = self.aim(body, range);
                let aim = Aim {
                    yaw: aim.yaw + self.rng.range(-spread, spread),
                    ..aim
                };
                self.shoot(striker, body, aim, speed, range, attack.power, look, impact);
            }
        }
    }

    /// Strikes every beast within `range` and `arc` of the way `body` faces,
    /// or, with none there, every one within `range` and `arc` of straight
    /// behind, turning to cut back at them.
    fn melee(&mut self, s: Striker, body: Body, range: f32, arc: f32, power: f32) -> usize {
        let ahead = facing(body.yaw);
        let near: Vec<(ActorId, f32)> = self
            .actors
            .values()
            .filter(|t| !t.friendly() && t.alive())
            .filter(|t| (t.body.z - body.z).abs() <= REACH_HIGH)
            .filter_map(|t| {
                let d = t.body.pos - body.pos;
                let dist = d.length();
                let along = if dist < 0.5 { 1.0 } else { ahead.dot(d * (1.0 / dist)) };
                (dist <= range + t.radius()).then_some((t.id, along))
            })
            .collect();
        let front: Vec<ActorId> = near.iter().filter(|(_, along)| *along >= arc.cos()).map(|(id, _)| *id).collect();
        let targets = if front.is_empty() {
            let back: Vec<ActorId> = near.iter().filter(|(_, along)| *along <= -arc.cos()).map(|(id, _)| *id).collect();
            if let (false, Some(a)) = (back.is_empty(), self.actors.get_mut(&s.by)) {
                a.pulse |= flag::BEHIND;
            }
            back
        } else {
            front
        };
        let n = targets.len();
        for t in targets {
            self.strike(s, t, power);
        }
        n
    }

    /// Where to shoot: level along the crosshair, or at a beast just off it.
    pub(crate) fn aim(&self, body: Body, range: f32) -> Aim {
        let ahead = facing(body.yaw);
        self.actors
            .values()
            .filter(|t| !t.friendly() && t.alive())
            .filter_map(|t| {
                let d = t.body.pos - body.pos;
                let dist = d.length();
                if dist > range || dist < 0.1 {
                    return None;
                }
                let off = ahead.dot(d * (1.0 / dist)).clamp(-1.0, 1.0).acos();
                let aim = Aim {
                    yaw: yaw_toward(d),
                    rise: rise_to(body, t),
                };
                (off < ASSIST).then_some((off + dist * 0.01, aim))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(Aim { yaw: body.yaw, rise: 0.0 }, |(_, aim)| aim)
    }

    #[allow(clippy::too_many_arguments, reason = "one shot's whole description")]
    pub(crate) fn shoot(&mut self, s: Striker, from: Body, aim: Aim, speed: f32, range: f32, power: f32, look: ShotLook, impact: Impact) {
        let id = self.next_flight();
        self.flights.push(Flight {
            id,
            striker: s,
            pos: from.pos + facing(aim.yaw) * 0.6,
            yaw: aim.yaw,
            z: from.z + SHOT_HEIGHT + aim.rise * 0.6,
            rise: aim.rise,
            speed: speed / TICK_HZ as f32,
            left: range,
            power,
            hit: Vec::new(),
            look,
            impact,
        });
    }

    fn use_skill(&mut self, id: ActorId, k: usize) {
        let now = self.now;
        let Some(a) = self.actors.get(&id) else {
            return;
        };
        let Some(h) = a.hero() else {
            return;
        };
        let skill = h.class.skills()[k];
        if now < a.skill_ready[k] || a.blood < u32::from(skill.cost()) {
            return;
        }
        let used = self.perform(id, skill);
        if !used {
            return;
        }
        if let Some(a) = self.actors.get_mut(&id) {
            a.blood -= u32::from(skill.cost());
            a.skill_ready[k] = now + (skill.cooldown_secs() * TICK_HZ as f32) as u32;
            a.pulse |= flag::SWING;
            let pos = a.body.pos;
            self.events.push((pos, Event::Skill { who: id, skill }));
        }
    }

    /// Does `skill`. False when there was nothing to do it to.
    fn perform(&mut self, id: ActorId, skill: Skill) -> bool {
        let now = self.now;
        let Some(a) = self.actors.get(&id) else {
            return false;
        };
        let Some(h) = a.hero() else {
            return false;
        };
        let (body, striker, heal) = (a.body, a.striker(now), h.derived.heal);
        let attack = h.gear.attack();
        match skill {
            Skill::Cleave => {
                self.melee(striker, body, 2.8, std::f32::consts::PI, 1.6);
                true
            }
            Skill::ShieldWall => {
                if let Some(a) = self.actors.get_mut(&id) {
                    a.guard_until = now + 5 * TICK_HZ;
                }
                for (b, _) in self.foes_near(body.pos, 12.0) {
                    if let Some(Kind::Beast(beast)) = self.actors.get_mut(&b).map(|x| &mut x.kind) {
                        beast.target = Some(id);
                    }
                }
                true
            }
            Skill::Charge => {
                let map = self.map.as_ref().expect("a room with heroes has a map");
                let mut end = body;
                let input = Input {
                    mv: Vec2::new(1.0, 0.0),
                    yaw: body.yaw,
                    ..Input::default()
                };
                for _ in 0..8 {
                    end = crate::physics::step(end, &input, Motion::walk(20.0), map).0;
                    if !self.foes_near(end.pos, 1.6).is_empty() {
                        break;
                    }
                }
                if let Some(a) = self.actors.get_mut(&id) {
                    a.body = end;
                }
                self.melee(striker, end, 2.4, 1.2, 1.8);
                true
            }
            Skill::Mend => {
                let target = self
                    .allies_near(id, body.pos, 14.0)
                    .into_iter()
                    .filter_map(|x| self.actors.get(&x))
                    .filter(|x| x.alive())
                    .min_by(|a, b| {
                        let fa = a.hp as f32 / a.max_hp().max(1) as f32;
                        let fb = b.hp as f32 / b.max_hp().max(1) as f32;
                        fa.total_cmp(&fb)
                    })
                    .map(|x| x.id);
                let Some(t) = target else { return false };
                self.heal(t, heal * 2);
                if let Some(x) = self.actors.get_mut(&t) {
                    x.blood = (x.blood + x.max_blood() / 6).min(x.max_blood());
                }
                true
            }
            Skill::Sanctuary => {
                for t in self.allies_near(id, body.pos, 9.0) {
                    self.heal(t, heal * 13 / 10);
                }
                true
            }
            Skill::Revive => {
                let down = self
                    .allies_near(id, body.pos, 12.0)
                    .into_iter()
                    .chain(
                        self.actors
                            .values()
                            .filter(|x| x.hero().is_some() && x.body.pos.distance(body.pos) <= 12.0)
                            .map(|x| x.id),
                    )
                    .find(|x| self.actors.get(x).is_some_and(|x| !x.alive()));
                let Some(t) = down else { return false };
                self.revive(t, 0.45);
                true
            }
            Skill::AimedShot => {
                let aim = self.aim(body, 30.0);
                self.shoot(striker, body, aim, 50.0, 30.0, 2.6, ShotLook::Arrow, Impact::Pierce);
                true
            }
            Skill::Volley => {
                let aim = self.aim(body, 24.0);
                let look = match attack.kind {
                    Reach::Shot { look, .. } => look,
                    Reach::Melee { .. } => ShotLook::Arrow,
                };
                for i in -2..=2 {
                    let aim = Aim {
                        yaw: aim.yaw + i as f32 * 0.14,
                        ..aim
                    };
                    self.shoot(striker, body, aim, 34.0, 24.0, 0.9, look, Impact::Single);
                }
                true
            }
            Skill::RapidFire => {
                if let Some(a) = self.actors.get_mut(&id) {
                    a.haste_until = now + 5 * TICK_HZ;
                }
                true
            }
            Skill::Turret => {
                let tid = self.fresh_id();
                let pos = crate::physics::slide(body.pos, body.pos + facing(body.yaw) * 1.5, 0.5, self.map());
                self.actors.insert(
                    tid,
                    Actor {
                        id: tid,
                        body: Body {
                            yaw: body.yaw,
                            ..Body::default()
                        },
                        hp: 200,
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
                        kind: Kind::Turret(Turret {
                            owner: id,
                            until: now + 15 * TICK_HZ,
                            attack: striker.attack * 6 / 10,
                            crit: striker.crit,
                        }),
                    },
                );
                self.place(tid, pos);
                true
            }
            Skill::Bomb => {
                let aim = self.aim(body, 9.0);
                self.shoot(striker, body, aim, 16.0, 9.0, 2.0, ShotLook::Bomb, Impact::Burst(3.5));
                true
            }
            Skill::Repair => {
                for t in self.allies_near(id, body.pos, 6.0) {
                    self.heal(t, heal + striker.attack / 3);
                }
                true
            }
        }
    }

    pub(crate) fn heal(&mut self, target: ActorId, amount: u32) {
        let Some(t) = self.actors.get_mut(&target) else {
            return;
        };
        if !t.alive() {
            return;
        }
        let before = t.hp;
        t.hp = (t.hp + amount).min(t.max_hp());
        let gained = t.hp - before;
        if gained > 0 {
            let pos = t.body.pos;
            self.events.push((pos, Event::Healed { target, amount: gained }));
        }
    }

    pub(crate) fn run_turrets(&mut self) {
        let now = self.now;
        let ids: Vec<ActorId> = self.actors.values().filter(|a| matches!(a.kind, Kind::Turret(_))).map(|a| a.id).collect();
        for id in ids {
            let Some(t) = self.actors.get(&id) else {
                continue;
            };
            if now < t.ready {
                continue;
            }
            let body = t.body;
            let Some(&(target, _)) = self.foes_near(body.pos, 18.0).first() else {
                continue;
            };
            let Some(goal) = self.actors.get(&target) else {
                continue;
            };
            let aim = Aim {
                yaw: yaw_toward(goal.body.pos - body.pos),
                rise: rise_to(body, goal),
            };
            let Some(t) = self.actors.get_mut(&id) else {
                continue;
            };
            t.ready = now + TICK_HZ / 2;
            t.body.yaw = aim.yaw;
            t.pulse |= flag::SWING;
            let s = t.striker(now);
            self.shoot(s, body, aim, 40.0, 18.0, 1.0, ShotLook::Bolt, Impact::Single);
        }
    }

    /// Moves every shot and lands those that hit.
    pub(crate) fn fly(&mut self) {
        let mut flights = std::mem::take(&mut self.flights);
        let mut kept = Vec::with_capacity(flights.len());
        for mut f in flights.drain(..) {
            let mut done = false;
            let mut travelled = 0.0;
            while travelled < f.speed && !done {
                let d = (f.speed - travelled).min(0.5);
                let next = f.pos + facing(f.yaw) * d;
                let z = f.z + f.rise * d;
                travelled += d;
                f.left -= d;
                let blocked = !crate::physics::clear_line(f.pos, next, self.map()) || self.map().height(next).is_some_and(|g| g > z);
                f.pos = next;
                f.z = z;
                if blocked {
                    done = true;
                    break;
                }
                let hit: Option<ActorId> = self
                    .actors
                    .values()
                    .filter(|t| t.alive() && t.friendly() != f.striker.hero)
                    .filter(|t| !f.hit.contains(&t.id))
                    .find(|t| t.body.pos.distance(f.pos) <= t.radius() + 0.35 && t.spans(f.z))
                    .map(|t| t.id);
                if let Some(t) = hit {
                    match f.impact {
                        Impact::Single => {
                            self.strike(f.striker, t, f.power);
                            done = true;
                        }
                        Impact::Pierce => self.strike(f.striker, t, f.power),
                        Impact::Burst(_) => done = true,
                    }
                    f.hit.push(t);
                }
                if f.left <= 0.0 {
                    done = true;
                }
            }
            if done {
                if let Impact::Burst(r) = f.impact {
                    self.burst(f.striker, f.pos, r, f.power);
                }
            } else {
                kept.push(f);
            }
        }
        self.flights = kept;
    }

    /// Drops fire on heroes out on a lava cave's leg, and ice on an ice
    /// cave's; a town's safe circle keeps them off.
    pub(crate) fn rain(&mut self) {
        use crate::world::Theme;
        let map = self.map();
        let under: Vec<(Vec2, ShotLook)> = self
            .actors
            .values()
            .filter(|a| a.hero().is_some() && a.alive() && map.route.town_at(a.body.pos).is_none())
            .filter_map(|a| match map.route.theme_at(a.body.pos) {
                Theme::LavaCave => Some((a.body.pos, ShotLook::Fireball)),
                Theme::IceCave => Some((a.body.pos, ShotLook::Hailstone)),
                _ => None,
            })
            .collect();
        for (pos, look) in under {
            if !self.rng.chance(1.0 / (RAIN_EVERY * TICK_HZ as f32)) {
                continue;
            }
            let tau = std::f32::consts::TAU;
            let at = pos + facing(self.rng.range(0.0, tau)) * (self.rng.unit().sqrt() * RAIN_SPREAD);
            let yaw = self.rng.range(0.0, tau);
            let Some(floor) = self.map().height(at) else {
                continue;
            };
            // `shoot` sets out 0.6 m along `aim`, `SHOT_HEIGHT` up.
            let across = RAIN_HEIGHT / RAIN_STEEP;
            let from = Body {
                pos: at - facing(yaw) * (across + 0.6),
                z: floor + RAIN_HEIGHT - SHOT_HEIGHT + RAIN_STEEP * 0.6,
                yaw,
                ..Body::default()
            };
            let level = self.map().route.level_at(at);
            let s = Striker {
                by: ActorId(0),
                attack: (RAIN_ATTACK * Species::scale(level)).round() as u32,
                crit: 0.0,
                hero: false,
                venom: 0.0,
            };
            let aim = Aim { yaw, rise: -RAIN_STEEP };
            self.shoot(s, from, aim, RAIN_SPEED, across + 2.0, 1.0, look, Impact::Burst(RAIN_BURST));
        }
    }

    /// Strikes everyone within `radius` of `at` that `s` would strike.
    fn burst(&mut self, s: Striker, at: Vec2, radius: f32, power: f32) {
        self.events.push((at, Event::Burst { at, radius }));
        let mut near: Vec<(ActorId, f32)> = self
            .actors
            .values()
            .filter(|a| a.friendly() != s.hero && a.alive())
            .map(|a| (a.id, a.body.pos.distance(at)))
            .filter(|(_, d)| *d <= radius)
            .collect();
        near.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        for (t, _) in near {
            self.strike(s, t, power);
        }
    }

    fn next_flight(&mut self) -> u32 {
        let id = self.next_flight;
        self.next_flight = self.next_flight.wrapping_add(1).max(1);
        id
    }

    /// Heroes that were felled since last tick stay down; checked here so a
    /// hero dropped by any path is downed the same way.
    pub(crate) fn down_the_fallen(&mut self) {
        let now = self.now;
        for a in self.actors.values_mut() {
            if a.hero().is_some() && a.alive() && a.hp == 0 {
                a.status = Status::Downed { until: now + DOWNED_TICKS };
                a.guard_until = 0;
                self.events.push((a.body.pos, Event::Downed { who: a.id }));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::mitigate;

    #[test]
    fn defense_softens_but_never_cancels() {
        assert!((mitigate(100.0, 0) - 100.0).abs() < 1e-4);
        assert!((mitigate(100.0, 50) - 50.0).abs() < 1e-4);
        assert!(mitigate(100.0, 10_000) > 0.0);
    }
}
