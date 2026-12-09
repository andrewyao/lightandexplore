//! Each actor's walk cycle, read off how it actually moves, so its limbs
//! keep pace with its feet.

use std::collections::{BTreeMap, BTreeSet};

use engine::figure::{Character, Hands, Pose, cycles_per_metre};
use game::beast::Species;
use game::world::Map;
use game::{ActorId, ActorState, Look, Vec2};

const MAX_GAP_MS: f64 = 100.0;
/// Further than this between frames is a respawn, not a step.
const TELEPORT: f32 = 3.0;
const SMOOTH_MS: f64 = 100.0;
const FALL_MS: f64 = 450.0;
/// How long a swing's lunge lasts.
const SWING_MS: f64 = 260.0;
/// Feet this far over the land is a full leap pose.
const AIR_FULL: f32 = 0.6;

/// The body a figure wears, or `None` for a turret, which is drawn in shapes.
pub fn character(look: Look) -> Option<Character> {
    Some(match look {
        Look::Hero { female: true, .. } => Character::Woman,
        Look::Hero { .. } => Character::Man,
        Look::Beast(Species::Wolf | Species::DireWolf) => Character::Wolf,
        Look::Beast(Species::Fox) => Character::Fox,
        Look::Beast(Species::Stag | Species::Guardian) => Character::Stag,
        Look::Beast(Species::Deer) => Character::Deer,
        Look::Turret => return None,
    })
}

#[derive(Copy, Clone, Debug)]
struct Gait {
    pos: Vec2,
    at_ms: f64,
    rough: f32,
    speed: f32,
    phase: f32,
    clock: f32,
    fall: f32,
    air: f32,
    swung_ms: f64,
}

impl Gait {
    fn at(pos: Vec2, at_ms: f64) -> Gait {
        Gait {
            pos,
            at_ms,
            rough: 0.0,
            speed: 0.0,
            phase: 0.0,
            clock: 0.0,
            fall: 0.0,
            air: 0.0,
            swung_ms: f64::NEG_INFINITY,
        }
    }

    fn step(&mut self, character: Character, pos: Vec2, fallen: bool, now_ms: f64) {
        let dt_ms = now_ms - self.at_ms;
        if dt_ms > 0.0 {
            let by = (dt_ms / FALL_MS) as f32;
            self.fall = if fallen {
                (self.fall + by).min(1.0)
            } else {
                (self.fall - by).max(0.0)
            };
            self.clock += (dt_ms.min(MAX_GAP_MS) / 1000.0) as f32;
        }
        let moved = pos.distance(self.pos);
        if dt_ms <= 0.0 && moved == 0.0 {
            return;
        }
        if moved > TELEPORT {
            self.rough = 0.0;
            self.speed = 0.0;
        } else if dt_ms > 0.0 && dt_ms <= MAX_GAP_MS {
            let sample = moved / (dt_ms / 1000.0) as f32;
            let k = 1.0 - (-dt_ms / SMOOTH_MS).exp() as f32;
            self.rough += (sample - self.rough) * k;
            self.speed += (self.rough - self.speed) * k;
            let metres = (dt_ms / 1000.0) as f32 * self.speed;
            let advance = metres * cycles_per_metre(character, self.speed);
            self.phase = (self.phase + advance).rem_euclid(1.0);
        }
        self.pos = pos;
        self.at_ms = now_ms;
    }
}

/// Walk cycles of every actor in view, kept across frames.
#[derive(Clone, Debug, Default)]
pub struct Gaits {
    walks: BTreeMap<ActorId, Gait>,
    at_ms: f64,
}

impl Gaits {
    pub fn update<'a>(&mut self, actors: impl Iterator<Item = &'a ActorState>, map: &Map, now_ms: f64) {
        self.at_ms = now_ms;
        let mut seen = BTreeSet::new();
        for a in actors {
            let Some(ch) = character(a.look) else {
                continue;
            };
            seen.insert(a.id);
            let fallen = a.downed();
            let g = self.walks.entry(a.id).or_insert_with(|| Gait {
                fall: f32::from(u8::from(fallen)),
                ..Gait::at(a.body.pos, now_ms)
            });
            g.step(ch, a.body.pos, fallen, now_ms);
            let land = map.height(a.body.pos).unwrap_or(a.body.z);
            g.air = ((a.body.z - land) / AIR_FULL).clamp(0.0, 1.0);
            if a.flags & game::flag::SWING != 0 && now_ms - g.swung_ms > SWING_MS {
                g.swung_ms = now_ms;
            }
        }
        self.walks.retain(|id, _| seen.contains(id));
    }

    pub fn pose(&self, id: ActorId) -> Pose {
        self.walks.get(&id).map_or_else(Pose::default, |g| Pose {
            phase: g.phase,
            speed: g.speed,
            air: g.air,
            clock: g.clock,
            hands: Hands::Free,
            fallen: g.fall * g.fall,
        })
    }

    /// How far through a swing `id` is, 0 to 1, or `None` when not swinging.
    pub fn swing(&self, id: ActorId) -> Option<f32> {
        let g = self.walks.get(&id)?;
        let t = (self.at_ms - g.swung_ms) / SWING_MS;
        (0.0..1.0).contains(&t).then_some(t as f32)
    }
}
