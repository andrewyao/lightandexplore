//! Errands: one objective for each leg of the road, taken in the town at
//! its start and done on reaching the town at its end.

use serde::{Deserialize, Serialize};

use crate::actor::{Actor, Kind};
use crate::authority::Room;
use crate::beast::Species;
use crate::geom::{Vec2, facing};
use crate::model::ActorId;
use crate::rng::Rng;
use crate::stats::Class;
use crate::world::{ChunkKey, Theme, mix, town_level};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Errand {
    /// Bring a frail traveller to the next town alive.
    Escort,
    /// Bring `HERD` deer to the next town, every one of them alive.
    Herd,
    /// Carry goods to the next town without taking a single wound.
    Cargo,
}

/// How many deer a herd is.
pub const HERD: usize = 3;

impl Errand {
    pub fn name(self) -> &'static str {
        match self {
            Errand::Escort => "Escort",
            Errand::Herd => "Herd",
            Errand::Cargo => "Cargo",
        }
    }

    pub fn brief(self) -> &'static str {
        match self {
            Errand::Escort => "A frail traveller needs company to the next town. Keep her alive.",
            Errand::Herd => "Drive three deer to the next town. Lose none of them.",
            Errand::Cargo => "Carry fragile goods to the next town. One wound and they break.",
        }
    }

    /// The errand of the road into town `leg`. A river's swim or a
    /// valley's glide is no road for fragile goods.
    pub fn of(seed: u64, leg: usize, theme: Theme) -> Errand {
        let open: &[Errand] = match theme {
            Theme::River | Theme::Valley => &[Errand::Escort, Errand::Herd],
            _ => &[Errand::Escort, Errand::Herd, Errand::Cargo],
        };
        let mut rng = Rng::new(mix(seed, 0x00e4_4a4d, leg as i64));
        open[rng.below(open.len())]
    }

    /// Experience and gold for reaching town `to`.
    pub fn reward(to: u16) -> (u32, u32) {
        let level = u32::from(town_level(usize::from(to)));
        (60 * level, 30 * level)
    }
}

/// A player's errand under way, as its HUD shows it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrandView {
    pub kind: Errand,
    pub to: u16,
    /// The ward's health in percent, the deer still alive, or 1 while the
    /// cargo is whole.
    pub state: u8,
}

/// A player's errand under way to town `to`.
#[derive(Clone, Debug)]
pub(crate) struct Run {
    pub to: u16,
    pub task: Task,
}

#[derive(Clone, Debug)]
pub(crate) enum Task {
    /// The ward walking with the player.
    Escort(ActorId),
    /// The deer still alive.
    Herd(Vec<ActorId>),
    Cargo,
}

impl Task {
    fn kind(&self) -> Errand {
        match self {
            Task::Escort(_) => Errand::Escort,
            Task::Herd(_) => Errand::Herd,
            Task::Cargo => Errand::Cargo,
        }
    }

    /// The actors the errand brought into the world.
    fn charges(&self) -> &[ActorId] {
        match self {
            Task::Escort(w) => std::slice::from_ref(w),
            Task::Herd(deer) => deer,
            Task::Cargo => &[],
        }
    }
}

impl Room {
    /// The errand the town `id` stands in offers it, if any.
    pub(crate) fn errand_offer(&self, id: ActorId) -> Option<Errand> {
        let a = self.actors.get(&id).filter(|a| a.alive())?;
        let h = a.hero().filter(|h| h.human)?;
        if self.errands.contains_key(&id) {
            return None;
        }
        let to = usize::from(self.in_town(a.body.pos)?) + 1;
        let errand = *self.map().route.errands.get(to)?;
        (h.errands & 1u64 << to == 0).then_some(errand)
    }

    pub(crate) fn errand_view(&self, id: ActorId) -> Option<ErrandView> {
        let run = self.errands.get(&id)?;
        let state = match &run.task {
            Task::Escort(w) => self.actors.get(w).map_or(0, |a| a.state(self.now).hp),
            Task::Herd(deer) => deer.iter().filter(|d| self.actors.contains_key(d)).count() as u8,
            Task::Cargo => 1,
        };
        Some(ErrandView {
            kind: run.task.kind(),
            to: run.to,
            state,
        })
    }

    /// `id` takes the errand of the road out of the town it stands in.
    pub(crate) fn take_errand(&mut self, id: ActorId) {
        let Some(kind) = self.errand_offer(id) else {
            return self.note(id, "No errand waits for you here.");
        };
        let Some(me) = self.actors.get(&id) else {
            return;
        };
        let (pos, yaw) = (me.body.pos, me.body.yaw);
        let from = self.in_town(pos).unwrap_or(0);
        let to = from + 1;
        let beside = |i: usize| pos - facing(yaw) * 2.0 + facing(yaw + std::f32::consts::FRAC_PI_2) * (i as f32 - 1.0) * 1.5;
        let task = match kind {
            Errand::Escort => {
                let name = self.rng.below(64) as u16;
                let ward = self.spawn_bot(Class::Healer, 1, beside(1), name, true, None);
                self.with_hero(ward, |h| h.ward_of = Some(id));
                Task::Escort(ward)
            }
            Errand::Herd => {
                let level = town_level(usize::from(from));
                let deer = (0..HERD)
                    .map(|i| {
                        let at = beside(i);
                        let d = self.spawn_beast(Species::Deer, level, at, ChunkKey::of(at), None);
                        if let Some(Kind::Beast(b)) = self.actors.get_mut(&d).map(|a| &mut a.kind) {
                            b.herd = Some(id);
                        }
                        d
                    })
                    .collect();
                Task::Herd(deer)
            }
            Errand::Cargo => Task::Cargo,
        };
        self.errands.insert(id, Run { to, task });
        self.note(id, format!("{}: {}", kind.name(), kind.brief()));
    }

    /// Ends `id`'s errand, whatever came of it, and takes its ward or deer
    /// out of the world.
    pub(crate) fn end_errand(&mut self, id: ActorId) -> Option<Run> {
        let run = self.errands.remove(&id)?;
        for c in run.task.charges() {
            self.actors.remove(c);
        }
        Some(run)
    }

    /// `id` gives up its errand, by choice or by `why`.
    pub(crate) fn fail_errand(&mut self, id: ActorId, why: &str) {
        if self.end_errand(id).is_some() {
            self.note(id, format!("{why} The errand failed."));
        }
    }

    /// Ends every errand that is won or lost this tick.
    pub(crate) fn run_errands(&mut self) {
        let ids: Vec<ActorId> = self.errands.keys().copied().collect();
        for id in ids {
            match self.outcome(id) {
                None => {}
                Some(Err(why)) => self.fail_errand(id, why),
                Some(Ok(())) => self.pay_errand(id),
            }
        }
    }

    fn outcome(&self, id: ActorId) -> Option<Result<(), &'static str>> {
        let run = self.errands.get(&id)?;
        let Some(me) = self.actors.get(&id).filter(|a| a.alive()) else {
            return Some(Err("You fell."));
        };
        match &run.task {
            Task::Escort(w) if !self.actors.get(w).is_some_and(Actor::alive) => {
                return Some(Err("She fell."));
            }
            Task::Herd(deer) if !deer.iter().all(|d| self.actors.contains_key(d)) => {
                return Some(Err("A deer was killed."));
            }
            // Poison and the water wear a hero without wounding it, so
            // only a blow, a fall, or a burn breaks the goods.
            Task::Cargo if me.hurt_at == self.now => {
                return Some(Err("You were hurt and the cargo broke."));
            }
            _ => {}
        }
        (self.in_town(me.body.pos) == Some(run.to)).then_some(Ok(()))
    }

    fn pay_errand(&mut self, id: ActorId) {
        let Some(run) = self.end_errand(id) else {
            return;
        };
        let (xp, gold) = Errand::reward(run.to);
        let pos = self.actors.get(&id).map_or(Vec2::ZERO, |a| a.body.pos);
        self.with_hero(id, |h| {
            h.errands |= 1u64 << run.to;
            h.pack.add_gold(gold);
        });
        self.award(id, pos, xp);
        let kind = run.task.kind();
        self.note(id, format!("{} done at town {}: +{xp} xp, +{gold} gold.", kind.name(), run.to + 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Route;

    #[test]
    fn cargo_never_crosses_a_river_or_a_valley() {
        let mut seen = std::collections::BTreeSet::new();
        for seed in 0..200 {
            let r = Route::new(seed);
            assert_eq!(r.errands.len(), r.legs.len());
            for (n, (t, e)) in r.legs.iter().zip(&r.errands).enumerate().skip(1) {
                if matches!(t, Theme::River | Theme::Valley) {
                    assert_ne!(*e, Errand::Cargo, "seed {seed} leg {n}");
                }
                seen.insert(format!("{e:?}"));
            }
            assert_eq!(r.errands, Route::new(seed).errands, "the same each time");
        }
        assert_eq!(seen.len(), 3, "every kind turns up");
    }
}
