//! What bot heroes and beasts decide each tick. Bots answer with the same
//! `Input` a player sends, so they move and fight by the same rules.

use crate::actor::{Kind, Status};
use crate::authority::Room;
use crate::combat::REACH_HIGH;
use crate::geom::{Vec2, facing, right, yaw_toward};
use crate::item::Reach;
use crate::model::{ActorId, Body, Input, TICK_HZ, flag};
use crate::stats::Class;

/// A companion further than this from its player catches up at once.
const TELEPORT: f32 = 60.0;
/// A companion takes on beasts this close to it or its player.
const GUARD_RADIUS: f32 = 15.0;
/// A wild bot hero fights back against beasts this close.
const WILD_RADIUS: f32 = 7.0;
/// A beast gives up a chase this far from home.
const LEASH: f32 = 40.0;
const GUARDIAN_LEASH: f32 = 22.0;
/// A beast at rest roams this far from home.
const ROAM: f32 = 6.0;
/// A leashed beast is home again this near it.
const HOME: f32 = 2.0;
/// How fast a beast at close quarters turns to follow its foe, radians a
/// second: a little slower than a hero circles it, so a flank can be won.
const BEAST_TURN: f32 = 2.2;
/// A beast bites only what is this far, radians, either side of its nose.
const BITE_ARC: f32 = 1.0;
/// Within this far past its bite, a beast squares up and turns at
/// `BEAST_TURN` instead of whipping round.
const CLOSE: f32 = 1.0;

impl Room {
    pub(crate) fn think_heroes(&mut self) {
        let ids: Vec<ActorId> = self
            .actors
            .values()
            .filter(|a| a.hero().is_some_and(|h| !h.human))
            .map(|a| a.id)
            .collect();
        for id in ids {
            let input = self.bot_input(id);
            if let Some(a) = self.actors.get_mut(&id) {
                a.input = input;
            }
        }
    }

    fn bot_input(&mut self, id: ActorId) -> Input {
        let now = self.now;
        let Some(a) = self.actors.get(&id) else {
            return Input::default();
        };
        let Some(h) = a.hero() else {
            return Input::default();
        };
        let body = a.body;
        let idle = Input {
            tick: crate::model::Tick(now),
            yaw: body.yaw,
            ..Input::default()
        };
        if !a.alive() {
            return idle;
        }
        let (class, owner, ward_of, slot) = (h.class, h.owner, h.ward_of, h.brain.slot);
        let ranged = matches!(h.gear.attack().kind, Reach::Shot { .. });
        let reach = match h.gear.attack().kind {
            Reach::Melee { range, .. } => range * 0.8,
            Reach::Shot { range, .. } => (range * 0.6).min(12.0),
        };
        let blood = a.blood;
        let ready = a.skill_ready;
        let hp_frac = a.hp as f32 / a.max_hp().max(1) as f32;
        let leader = owner.or(ward_of).and_then(|o| self.actors.get(&o)).map(|o| o.body);

        if let Some(lead) = leader
            && lead.pos.distance(body.pos) > TELEPORT
        {
            self.place(id, lead.pos - facing(lead.yaw) * 2.0);
            return idle;
        }

        let mut input = idle;
        // A ward never fights: it keeps close behind its player.
        if let Some(lead) = leader.filter(|_| ward_of.is_some()) {
            walk_to(body, lead.pos - facing(lead.yaw) * 1.5, &mut input);
            self.unstick(id, body, &mut input);
            return input;
        }

        let skill_ok = |k: usize| {
            now >= ready[k] && blood >= u32::from(class.skills()[k].cost())
        };

        // Healers mend before they fight.
        if class == Class::Healer {
            let allies = self.allies_near(id, body.pos, 14.0);
            let downed = allies
                .iter()
                .any(|x| self.actors.get(x).is_some_and(|x| !x.alive()));
            if downed && skill_ok(2) {
                input.skill = 3;
                return input;
            }
            let hurt: Vec<f32> = allies
                .iter()
                .filter_map(|x| self.actors.get(x))
                .filter(|x| x.alive())
                .map(|x| x.hp as f32 / x.max_hp().max(1) as f32)
                .collect();
            if hurt.iter().filter(|f| **f < 0.7).count() >= 2 && skill_ok(1) {
                input.skill = 2;
                return input;
            }
            if hurt.iter().any(|f| *f < 0.55) && skill_ok(0) {
                input.skill = 1;
                return input;
            }
        }

        let anchor = leader.map_or(body.pos, |l| l.pos);
        let radius = if owner.is_some() {
            GUARD_RADIUS
        } else {
            WILD_RADIUS
        };
        let threat = self
            .foes_near(body.pos, radius)
            .into_iter()
            .chain(self.foes_near(anchor, radius))
            .filter(|(b, _)| {
                // Timid deer only matter to a companion's hunt.
                self.actors
                    .get(b)
                    .and_then(|x| x.beast())
                    .is_some_and(|x| !x.species.spec().timid || owner.is_some())
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(b, _)| b);

        if let Some(t) = threat.and_then(|t| self.actors.get(&t)) {
            let to = t.body.pos - body.pos;
            let dist = to.length();
            input.yaw = yaw_toward(to);
            if dist > reach {
                input.mv = Vec2::new(1.0, 0.0);
            } else if ranged && dist < reach * 0.4 {
                input.mv = Vec2::new(-1.0, 0.0);
            }
            input.attack = dist <= reach + t.radius();
            let crowd = self.foes_near(body.pos, 3.0).len();
            match class {
                Class::Fighter if crowd >= 2 && skill_ok(0) => input.skill = 1,
                Class::Fighter if hp_frac < 0.5 && skill_ok(1) => input.skill = 2,
                Class::Fighter if dist > 4.0 && dist < 8.0 && skill_ok(2) => input.skill = 3,
                Class::Archer if self.foes_near(t.body.pos, 4.0).len() >= 2 && skill_ok(1) => {
                    input.skill = 2
                }
                Class::Archer if skill_ok(0) => input.skill = 1,
                Class::Mechanic if skill_ok(0) => input.skill = 1,
                Class::Mechanic if dist < 9.0 && self.foes_near(t.body.pos, 3.5).len() >= 2 && skill_ok(1) => {
                    input.skill = 2
                }
                Class::Mechanic if hp_frac < 0.5 && skill_ok(2) => input.skill = 3,
                _ => {}
            }
        } else if let Some(lead) = leader {
            // Follow in a fan behind the player.
            let side = (f32::from(slot % 3) - 1.0) * 1.8;
            let back = 2.5 + f32::from(slot / 3) * 1.8;
            walk_to(body, lead.pos - facing(lead.yaw) * back + right(lead.yaw) * side, &mut input);
        }

        self.unstick(id, body, &mut input);
        input
    }

    /// A bot that has not moved while trying to sidesteps for a moment.
    fn unstick(&mut self, id: ActorId, body: Body, input: &mut Input) {
        let now = self.now;
        let side = if self.rng.chance(0.5) { 1.0 } else { -1.0 };
        let Some(h) = self.actors.get_mut(&id).and_then(|a| a.hero_mut()) else {
            return;
        };
        let b = &mut h.brain;
        let trying = input.mv.length() > 0.5;
        // Climbing counts as getting somewhere, though it barely moves along the ground.
        if trying && body.pos.distance(b.last_pos) + (body.z - b.last_z).abs() < 0.05 {
            b.stuck += 1;
        } else {
            b.stuck = 0;
        }
        b.last_pos = body.pos;
        b.last_z = body.z;
        if b.stuck > 6 {
            b.stuck = 0;
            b.sidestep_until = now + TICK_HZ;
            b.side = side;
        }
        if now < b.sidestep_until {
            input.mv = Vec2::new(0.3, b.side);
        }
    }

    pub(crate) fn think_beasts(&mut self) {
        let now = self.now;
        let ids: Vec<ActorId> = self
            .actors
            .values()
            .filter(|a| a.beast().is_some())
            .map(|a| a.id)
            .collect();
        for id in ids {
            self.beast_step(id, now);
        }
    }

    fn beast_step(&mut self, id: ActorId, now: u32) {
        let Some(a) = self.actors.get(&id) else { return };
        let Some(b) = a.beast() else { return };
        let spec = b.species.spec();
        let body = a.body;
        let leash = if b.guards.is_some() {
            GUARDIAN_LEASH
        } else {
            LEASH
        };
        let home = b.home;
        let herder = b.herd.and_then(|p| self.actors.get(&p)).map(|p| p.body);
        if let Some(lead) = herder
            && lead.pos.distance(body.pos) > TELEPORT
        {
            self.place(id, lead.pos - facing(lead.yaw) * 3.0);
            return;
        }
        // Past the leash it turns for home and keeps on until it is there,
        // so it does not dither at the leash's edge, turning each tick.
        let homing =
            herder.is_none() && (b.homing || body.pos.distance(home) > leash) && body.pos.distance(home) > HOME;

        // Keep a target that is still up and near; else look for one.
        let mut target = b.target.filter(|t| {
            self.actors.get(t).is_some_and(|x| {
                x.alive() && x.friendly() && x.body.pos.distance(body.pos) < spec.aggro * 2.5
            })
        });
        if homing || herder.is_some() {
            target = None;
        }
        if target.is_none() && !homing && herder.is_none() {
            target = self
                .actors
                .values()
                .filter(|x| x.alive() && x.prey())
                .filter(|x| x.body.pos.distance(body.pos) <= spec.aggro)
                .min_by(|p, q| {
                    p.body
                        .pos
                        .distance(body.pos)
                        .total_cmp(&q.body.pos.distance(body.pos))
                })
                .map(|x| x.id);
        }

        let mut goal: Option<Vec2> = None;
        let mut speed = spec.speed;
        let mut bite: Option<ActorId> = None;
        let mut close = false;
        if let Some(t) = target.and_then(|t| self.actors.get(&t)) {
            let d = t.body.pos.distance(body.pos);
            close = !spec.timid && d <= spec.reach + t.radius() + CLOSE;
            if spec.timid {
                goal = Some(body.pos + (body.pos - t.body.pos).normalize_or_zero() * 6.0);
            } else if d > spec.reach + t.radius() || (t.body.z - body.z).abs() > REACH_HIGH {
                goal = Some(t.body.pos);
            } else {
                bite = Some(t.id);
            }
        } else if let Some(lead) = herder {
            // A herd trails its herder loosely, each deer to a side by its id.
            let side = (id.0 % 3) as f32 - 1.0;
            let spot = lead.pos - facing(lead.yaw) * 4.0 + right(lead.yaw) * side * 1.8;
            goal = Some(spot).filter(|s| s.distance(body.pos) > 1.2);
        } else if homing || body.pos.distance(home) > ROAM {
            goal = Some(home);
        } else {
            let wander = b.wander;
            let due = now >= b.wander_at;
            speed *= 0.3;
            if due {
                // Inside the ring it roams, or it would walk out and turn back.
                let p = home + facing(self.rng.range(0.0, std::f32::consts::TAU)) * self.rng.range(0.0, ROAM - 1.0);
                let next = now + (self.rng.range(3.0, 7.0) * TICK_HZ as f32) as u32;
                if let Some(Kind::Beast(b)) = self.actors.get_mut(&id).map(|x| &mut x.kind) {
                    b.wander = Some(p);
                    b.wander_at = next;
                }
                goal = Some(p);
            } else {
                goal = wander.filter(|w| w.distance(body.pos) > 0.6);
            }
        }

        let map = self.map.as_ref().expect("a room with beasts has a map");
        let Some(a) = self.actors.get_mut(&id) else { return };
        if let Kind::Beast(b) = &mut a.kind {
            // A deer keeps what it flees, or at the edge of its fright it
            // would turn back each tick.
            b.target = target;
            b.homing = homing;
        }
        if let Some(g) = goal {
            let to = g - body.pos;
            if to.length() > 0.2 {
                let yaw = yaw_toward(to);
                let step = (speed / TICK_HZ as f32).min(to.length());
                let to = body.pos + facing(yaw) * step;
                let turned = if close { turn(body.yaw, yaw, BEAST_TURN / TICK_HZ as f32) } else { yaw };
                a.body = crate::physics::prowl(Body { yaw: turned, ..body }, to, a.radius(), spec.gait, map);
            }
        }
        if let Some(t) = bite {
            let goal = self.actors.get(&t).map(|x| x.body.pos);
            let Some(a) = self.actors.get_mut(&id) else { return };
            let Some(g) = goal else { return };
            let want = yaw_toward(g - a.body.pos);
            a.body.yaw = turn(a.body.yaw, want, BEAST_TURN / TICK_HZ as f32);
            let facing_it = (want - a.body.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            if facing_it.abs() <= BITE_ARC && now >= a.ready && a.status == Status::Alive {
                a.ready = now + (spec.every * TICK_HZ as f32) as u32;
                a.pulse |= flag::SWING;
                let s = a.striker(now);
                self.strike(s, t, 1.0);
            }
        }
    }
}

/// Heads for `spot` till within a metre of it.
fn walk_to(body: Body, spot: Vec2, input: &mut Input) {
    let to = spot - body.pos;
    if to.length() > 1.0 {
        input.yaw = yaw_toward(to);
        input.mv = Vec2::new(1.0, 0.0);
    }
}

/// `from` turned toward `to` by at most `by` radians, the short way round.
fn turn(from: f32, to: f32, by: f32) -> f32 {
    let off = (to - from + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    from + off.clamp(-by, by)
}
