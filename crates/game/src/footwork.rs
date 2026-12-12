//! Footwork: a hero holding a blade at a beast circles it on its own,
//! striking from the beast's left, its back, its right, then its front,
//! facing it all the while, as the beast turns, slower, to keep it in sight.
//!
//! It runs on the client and only shapes the `Input` it sends, so the room
//! and the prediction move the hero alike. The camera keeps the player's own
//! yaw and stands still on the fight's stage while the hero moves about.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use crate::geom::{Vec2, facing, right, yaw_toward};
use crate::item::Reach;
use crate::model::{ActorId, ActorState, Look, flag};
use crate::physics::BODY_RADIUS;
use crate::replica::ViewState;

/// Where to strike from, in turn, as bearings off the beast's front: the
/// side the fight began on. Its left, its back, its right, its front.
const ROUND: [f32; 4] = [-FRAC_PI_2, PI, FRAC_PI_2, 0.0];
/// Near enough to a stand to strike from it, metres.
const THERE: f32 = 0.3;
/// How far round the ring the hero heads ahead of itself, radians: short
/// enough a chord that it never cuts across the beast.
const LEAD: f32 = 0.7;
/// Takes up a fight with a beast this far past the ring, metres.
const ENGAGE: f32 = 2.5;
/// Lets a fight go once its beast is this far past the ring.
const LOSE: f32 = 6.0;
/// Keeps circling this many ticks after the attack button lets go, so one
/// click is a whole step and strike.
const GRACE: u32 = 12;
/// Ticks to wait at a stand for the blow before moving on regardless.
const PATIENCE: u32 = 30;

/// One fight's steps.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Footwork {
    pub foe: ActorId,
    /// The bearing from the beast to the hero when the fight began.
    front: f32,
    stand: usize,
    /// Ticks at the current stand, striking; `None` while moving to it.
    striking: Option<u32>,
}

/// What to send this tick.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Steer {
    pub mv: Vec2,
    pub yaw: f32,
    pub attack: bool,
}

impl Footwork {
    pub fn engage(foe: ActorId, foe_at: Vec2, me: Vec2) -> Footwork {
        Footwork {
            foe,
            front: yaw_toward(me - foe_at),
            stand: 0,
            striking: None,
        }
    }

    /// The ring's radius: well inside the weapon's `range`, outside both
    /// bodies.
    pub fn ring(range: f32, foe_radius: f32) -> f32 {
        (foe_radius + range * 0.6).max(foe_radius + BODY_RADIUS + 0.3)
    }

    /// Where the hero first stood, which the camera keeps to.
    pub fn stage(&self, foe_at: Vec2, ring: f32) -> Vec2 {
        foe_at + facing(self.front) * ring
    }

    fn goal(&self) -> f32 {
        self.front + ROUND[self.stand]
    }

    /// The blow from this stand landed: on to the next.
    pub fn struck(&mut self) {
        if self.striking.is_some() {
            self.stand = (self.stand + 1) % ROUND.len();
            self.striking = None;
        }
    }

    /// One tick: face the beast, move round the ring toward the stand, and
    /// once there, strike.
    pub fn step(&mut self, me: Vec2, foe_at: Vec2, ring: f32) -> Steer {
        let yaw = yaw_toward(foe_at - me);
        let at = yaw_toward(me - foe_at);
        let stand = foe_at + facing(self.goal()) * ring;
        if self.striking.is_none() && me.distance(stand) < THERE {
            self.striking = Some(0);
        }
        if let Some(n) = &mut self.striking {
            *n += 1;
            if *n > PATIENCE {
                self.struck();
            }
        }
        let off = wrap(self.goal() - at).clamp(-LEAD, LEAD);
        let to = foe_at + facing(at + off) * ring - me;
        let d = to.length();
        // Full pace until the last half metre, so it settles, not overshoots.
        let w = if d > 1e-3 { to * ((d / 0.5).min(1.0) / d) } else { Vec2::ZERO };
        Steer {
            mv: Vec2::new(w.dot(facing(yaw)), w.dot(right(yaw))),
            yaw,
            attack: self.striking.is_some(),
        }
    }
}

/// `a` in `-π..π`.
fn wrap(a: f32) -> f32 {
    (a + PI).rem_euclid(TAU) - PI
}

fn radius(a: &ActorState) -> f32 {
    match a.look {
        Look::Beast(s) => s.spec().radius,
        _ => BODY_RADIUS,
    }
}

/// The client's side of footwork: when to take up a fight, when to let it
/// go, and what each tick sends.
#[derive(Clone, Debug, Default)]
pub struct Fight {
    on: Option<Footwork>,
    /// Ticks since the attack button was last down.
    since: u32,
}

impl Fight {
    /// Shapes this tick's `(mv, yaw, attack)` as the player meant them into
    /// footwork, while the player holds attack at a beast in reach of a
    /// blade and touches no movement key.
    pub fn steer(&mut self, view: &ViewState, mv: Vec2, yaw: f32, attack: bool) -> (Vec2, f32, bool) {
        self.since = if attack { 0 } else { self.since.saturating_add(1) };
        let mine = (mv, yaw, attack);
        let (Some(me), Some(range)) = (view.me.as_ref(), melee(view)) else {
            self.on = None;
            return mine;
        };
        if mv != Vec2::ZERO || me.downed() || self.since > GRACE {
            self.on = None;
            return mine;
        }
        if let Some(f) = &self.on
            && !view
                .actor(f.foe)
                .is_some_and(|b| live(b) && b.body.pos.distance(me.body.pos) < Footwork::ring(range, radius(b)) + LOSE)
        {
            self.on = None;
        }
        if self.on.is_none() && attack {
            self.on = view
                .others
                .iter()
                .filter(|b| live(b) && (b.body.z - me.body.z).abs() < 1.8)
                .map(|b| (b, b.body.pos.distance(me.body.pos) - Footwork::ring(range, radius(b))))
                .filter(|(_, past)| *past < ENGAGE)
                .min_by(|p, q| p.1.total_cmp(&q.1))
                .map(|(b, _)| Footwork::engage(b.id, b.body.pos, me.body.pos));
        }
        let Some(f) = &mut self.on else { return mine };
        let Some(foe) = view.actor(f.foe) else {
            return mine;
        };
        if me.flags & flag::SWING != 0 {
            f.struck();
        }
        let s = f.step(me.body.pos, foe.body.pos, Footwork::ring(range, radius(foe)));
        (s.mv, s.yaw, s.attack)
    }

    /// Where the camera should stand while circling: the hero's first stand.
    pub fn stage(&self, view: &ViewState) -> Option<Vec2> {
        let f = self.on.as_ref()?;
        let foe = view.actor(f.foe)?;
        Some(f.stage(foe.body.pos, Footwork::ring(melee(view)?, radius(foe))))
    }
}

/// A beast to circle: a herded deer is in your care, not a foe.
fn live(a: &ActorState) -> bool {
    a.is_beast() && a.hp > 0 && a.flags & flag::WARD == 0
}

/// The reach of the blade in your hand, or `None` with a ranged weapon.
fn melee(view: &ViewState) -> Option<f32> {
    match view.sheet?.gear.attack().kind {
        Reach::Melee { range, .. } => Some(range),
        Reach::Shot { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Walks `me` by `s` for one tick at 5 m/s, as `physics::step` would on
    /// open ground.
    fn walk(me: Vec2, s: Steer) -> Vec2 {
        me + (facing(s.yaw) * s.mv.x + right(s.yaw) * s.mv.y) * (5.0 / 20.0)
    }

    #[test]
    fn a_hero_circles_to_the_left_back_right_and_front_striking_at_each() {
        let foe = Vec2::new(0.0, 0.0);
        let ring = Footwork::ring(2.2, 0.5);
        let mut me = Vec2::new(0.0, ring);
        let mut f = Footwork::engage(ActorId(9), foe, me);
        let mut stands = Vec::new();
        for _ in 0..400 {
            let s = f.step(me, foe, ring);
            assert!((wrap(s.yaw - yaw_toward(foe - me))).abs() < 1e-4, "faces the beast");
            assert!(me.distance(foe) > 0.5 + BODY_RADIUS, "never walks through it: {me:?}");
            if s.attack {
                stands.push(yaw_toward(me - foe));
                f.struck();
            }
            me = walk(me, s);
        }
        let first: Vec<f32> = stands.iter().take(4).copied().collect();
        let want = [-FRAC_PI_2, PI, FRAC_PI_2, 0.0];
        for (got, want) in first.iter().zip(want) {
            assert!(wrap(got - want).abs() < 0.25, "struck from {first:?}");
        }
        assert!(stands.len() >= 8, "goes round and round: {}", stands.len());
    }

    #[test]
    fn it_waits_at_a_stand_for_its_blow_then_moves_on_anyway() {
        let foe = Vec2::new(0.0, 0.0);
        let ring = Footwork::ring(2.2, 0.5);
        let mut me = Vec2::new(0.0, ring);
        let mut f = Footwork::engage(ActorId(9), foe, me);
        let mut struck_at = None;
        for t in 0..200 {
            let s = f.step(me, foe, ring);
            if s.attack && struck_at.is_none() {
                struck_at = Some(t);
            }
            me = walk(me, s);
        }
        let t = struck_at.expect("reached the first stand");
        assert!(t < 20, "reached it quickly: {t}");
        assert!(wrap(yaw_toward(me - foe) - FRAC_PI_2).abs() > 0.5, "did not wait forever at the left");
    }
}
