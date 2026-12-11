//! What the player hears: a cue for each room event worth a sound, and each
//! cue's sound as a table of tones the wasm shell synthesizes.

use game::{ActorId, Event, Vec2, ViewState};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Wave {
    Sine,
    Triangle,
    Square,
    Saw,
    Noise,
}

/// One synthesized voice: a linear attack to `gain`, then an exponential
/// fall to silence at `at_s + dur_s`, gliding from `from_hz` to `to_hz`.
/// Noise ignores the pitch.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Tone {
    pub wave: Wave,
    pub from_hz: f32,
    pub to_hz: f32,
    pub at_s: f32,
    pub attack_s: f32,
    pub dur_s: f32,
    pub gain: f32,
    pub lowpass_hz: Option<f32>,
}

const fn tone(wave: Wave, from_hz: f32, to_hz: f32, at_s: f32, dur_s: f32, gain: f32) -> Tone {
    Tone {
        wave,
        from_hz,
        to_hz,
        at_s,
        attack_s: 0.005,
        dur_s,
        gain,
        lowpass_hz: None,
    }
}

impl Tone {
    pub const fn lowpass(self, hz: f32) -> Tone {
        Tone {
            lowpass_hz: Some(hz),
            ..self
        }
    }

    pub const fn attack(self, s: f32) -> Tone {
        Tone {
            attack_s: s,
            ..self
        }
    }
}

/// Something to hear. `near` is 1 at the listener and falls with distance.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Cue {
    /// A blow lands on someone else.
    Strike { near: f32, crit: bool },
    /// A blow lands on you.
    Hurt,
    /// A blow misses.
    Whiff { near: f32 },
    /// You are healed.
    Heal,
    /// A skill is used.
    Cast { near: f32 },
    Boom { near: f32 },
    /// You fall.
    Fall,
    /// Someone else falls.
    Down { near: f32 },
    /// You are back on your feet.
    Rise,
    LevelUp,
    /// A guardian fell and its town's gates open.
    GateOpen,
    /// You saved at a town.
    Saved,
}

use Wave::{Noise, Saw, Sine, Square, Triangle};

const STRIKE: &[Tone] = &[
    tone(Noise, 0.0, 0.0, 0.0, 0.06, 0.30).lowpass(2200.0),
    tone(Triangle, 320.0, 160.0, 0.0, 0.08, 0.16),
];
const CRIT: &[Tone] = &[
    tone(Noise, 0.0, 0.0, 0.0, 0.09, 0.36).lowpass(3500.0),
    tone(Square, 520.0, 200.0, 0.0, 0.12, 0.12).lowpass(2400.0),
    tone(Triangle, 1320.0, 1320.0, 0.02, 0.18, 0.10),
];
const HURT: &[Tone] = &[
    tone(Saw, 200.0, 70.0, 0.0, 0.30, 0.18).lowpass(900.0),
    tone(Noise, 0.0, 0.0, 0.0, 0.12, 0.28).lowpass(600.0),
];
const WHIFF: &[Tone] = &[tone(Noise, 0.0, 0.0, 0.0, 0.14, 0.16)
    .lowpass(1500.0)
    .attack(0.05)];
const HEAL: &[Tone] = &[
    tone(Sine, 523.0, 523.0, 0.0, 0.25, 0.12),
    tone(Sine, 784.0, 784.0, 0.08, 0.35, 0.10),
];
const CAST: &[Tone] = &[
    tone(Triangle, 300.0, 900.0, 0.0, 0.22, 0.12).lowpass(2600.0),
    tone(Sine, 600.0, 1200.0, 0.04, 0.20, 0.08),
];
const BOOM: &[Tone] = &[
    tone(Noise, 0.0, 0.0, 0.0, 0.55, 0.45).lowpass(700.0),
    tone(Sine, 90.0, 35.0, 0.0, 0.50, 0.35),
];
const FALL: &[Tone] = &[
    tone(Triangle, 440.0, 392.0, 0.0, 0.25, 0.22).lowpass(2000.0),
    tone(Triangle, 330.0, 294.0, 0.22, 0.45, 0.22).lowpass(1500.0),
    tone(Sine, 147.0, 110.0, 0.22, 0.80, 0.18),
];
const DOWN: &[Tone] = &[
    tone(Triangle, 392.0, 330.0, 0.0, 0.30, 0.18).lowpass(1600.0),
];
const RISE: &[Tone] = &[
    tone(Sine, 392.0, 392.0, 0.0, 0.15, 0.14),
    tone(Sine, 523.0, 523.0, 0.06, 0.15, 0.14),
    tone(Sine, 659.0, 659.0, 0.12, 0.30, 0.14),
];
const LEVEL_UP: &[Tone] = &[
    tone(Triangle, 523.0, 523.0, 0.0, 0.15, 0.20),
    tone(Triangle, 659.0, 659.0, 0.12, 0.15, 0.20),
    tone(Triangle, 784.0, 784.0, 0.24, 0.15, 0.20),
    tone(Triangle, 1047.0, 1047.0, 0.36, 0.70, 0.22),
    tone(Sine, 262.0, 262.0, 0.36, 0.80, 0.20),
];
const GATE_OPEN: &[Tone] = &[
    tone(Sine, 98.0, 98.0, 0.0, 1.2, 0.30).attack(0.08),
    tone(Triangle, 392.0, 392.0, 0.0, 0.20, 0.18),
    tone(Triangle, 494.0, 494.0, 0.18, 0.20, 0.18),
    tone(Triangle, 587.0, 587.0, 0.36, 0.20, 0.18),
    tone(Triangle, 784.0, 784.0, 0.54, 0.90, 0.22),
];
const SAVED: &[Tone] = &[
    tone(Sine, 880.0, 880.0, 0.0, 0.40, 0.12),
    tone(Sine, 1320.0, 1320.0, 0.10, 0.50, 0.08),
];

impl Cue {
    pub fn patch(self) -> &'static [Tone] {
        match self {
            Cue::Strike { crit: false, .. } => STRIKE,
            Cue::Strike { crit: true, .. } => CRIT,
            Cue::Hurt => HURT,
            Cue::Whiff { .. } => WHIFF,
            Cue::Heal => HEAL,
            Cue::Cast { .. } => CAST,
            Cue::Boom { .. } => BOOM,
            Cue::Fall => FALL,
            Cue::Down { .. } => DOWN,
            Cue::Rise => RISE,
            Cue::LevelUp => LEVEL_UP,
            Cue::GateOpen => GATE_OPEN,
            Cue::Saved => SAVED,
        }
    }

    /// Scales every tone of the patch.
    pub fn level(self) -> f32 {
        match self {
            Cue::Strike { near, .. }
            | Cue::Whiff { near }
            | Cue::Cast { near }
            | Cue::Boom { near }
            | Cue::Down { near } => near,
            _ => 1.0,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Cue::Strike { crit: false, .. } => "strike",
            Cue::Strike { crit: true, .. } => "crit",
            Cue::Hurt => "hurt",
            Cue::Whiff { .. } => "whiff",
            Cue::Heal => "heal",
            Cue::Cast { .. } => "cast",
            Cue::Boom { .. } => "boom",
            Cue::Fall => "fall",
            Cue::Down { .. } => "down",
            Cue::Rise => "rise",
            Cue::LevelUp => "level-up",
            Cue::GateOpen => "gate-open",
            Cue::Saved => "saved",
        }
    }
}

/// Beyond this many metres a sound is not heard.
pub const EARSHOT: f32 = 40.0;
/// The distance at which a sound is half as loud as at the listener.
const HALF_AT: f32 = 6.0;

/// How loud a sound `d` metres away is, or `None` out of earshot.
pub fn near(d: f32) -> Option<f32> {
    (d < EARSHOT).then(|| 1.0 / (1.0 + d.max(0.0) / HALF_AT))
}

fn near_at(view: &ViewState<'_>, at: Vec2) -> Option<f32> {
    near(view.me?.body.pos.distance(at))
}

fn near_to(view: &ViewState<'_>, id: ActorId) -> Option<f32> {
    near_at(view, view.actor(id)?.body.pos)
}

/// The cue for a room event, heard from your hero.
pub fn event(view: &ViewState<'_>, e: &Event) -> Option<Cue> {
    let you = view.you;
    match *e {
        Event::Hit { target, .. } if target == you => Some(Cue::Hurt),
        Event::Hit { target, crit, .. } => near_to(view, target).map(|near| Cue::Strike { near, crit }),
        Event::Dodged { target } => near_to(view, target).map(|near| Cue::Whiff { near }),
        Event::Healed { target, .. } if target == you => Some(Cue::Heal),
        Event::Healed { .. } => None,
        Event::Downed { who } | Event::Died { who } if who == you => Some(Cue::Fall),
        Event::Downed { who } => view
            .actor(who)
            .filter(|a| a.is_hero())
            .and_then(|a| near_at(view, a.body.pos))
            .map(|near| Cue::Down { near }),
        Event::Died { .. } => None,
        Event::Revived { who } | Event::Respawned { who } if who == you => Some(Cue::Rise),
        Event::Revived { .. } | Event::Respawned { .. } => None,
        Event::LevelUp { who, .. } if who == you => Some(Cue::LevelUp),
        Event::LevelUp { .. } => None,
        Event::Slain { .. } => Some(Cue::GateOpen),
        Event::Saved { who, .. } if who == you => Some(Cue::Saved),
        Event::Saved { .. } => None,
        Event::Burst { at, .. } => near_at(view, at).map(|near| Cue::Boom { near }),
        Event::Skill { who, .. } => near_to(view, who).map(|near| Cue::Cast { near }),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeSet;

    use game::beast::Species;
    use game::world::Map;
    use game::{ActorState, Body, Look};

    use super::*;

    pub(crate) fn beast(id: u32, species: Species, x: f32) -> ActorState {
        ActorState {
            id: ActorId(id),
            look: Look::Beast(species),
            body: Body {
                pos: Vec2::new(x, 0.0),
                ..Body::default()
            },
            hp: 100,
            level: 1,
            flags: 0,
            name: 0,
        }
    }

    pub(crate) fn hero(id: u32, x: f32) -> ActorState {
        ActorState {
            look: Look::Hero {
                class: game::stats::Class::Fighter,
                female: false,
                weapon: None,
                shield: false,
                weapon_glow: 0,
                wheels: false,
            },
            ..beast(id, Species::Wolf, x)
        }
    }

    /// Runs `f` on a view with you at the origin among `others`.
    pub(crate) fn with_view<R>(others: Vec<ActorState>, f: impl FnOnce(&ViewState<'_>) -> R) -> R {
        let map = Map::new(1);
        let opened = BTreeSet::new();
        let view = ViewState {
            you: ActorId(1),
            host: None,
            me: Some(hero(1, 0.0)),
            others,
            flights: Vec::new(),
            loot: &[],
            map: &map,
            towns: &[],
            roster: &[],
            party: None,
            sheet: None,
            vitals: None,
            opened: &opened,
        };
        f(&view)
    }

    fn level(c: Option<Cue>) -> f32 {
        c.map_or(0.0, Cue::level)
    }

    #[test]
    fn a_far_blow_is_quieter_than_a_near_one_and_beyond_earshot_is_silent() {
        let others = vec![
            beast(2, Species::Wolf, 2.0),
            beast(3, Species::Wolf, 25.0),
            beast(4, Species::Wolf, EARSHOT + 1.0),
        ];
        with_view(others, |v| {
            let hit = |id| {
                event(
                    v,
                    &Event::Hit {
                        target: ActorId(id),
                        amount: 5,
                        crit: false,
                    },
                )
            };
            let (close, far) = (level(hit(2)), level(hit(3)));
            assert!(1.0 > close && close > far && far > 0.0, "{close} {far}");
            assert_eq!(hit(4), None);
        });
    }

    #[test]
    fn events_about_you_sound_different_from_events_about_others() {
        with_view(vec![hero(2, 3.0)], |v| {
            let (you, them) = (ActorId(1), ActorId(2));
            let hit = |target, crit| Event::Hit {
                target,
                amount: 9,
                crit,
            };
            assert_eq!(event(v, &hit(you, false)), Some(Cue::Hurt));
            assert!(matches!(
                event(v, &hit(them, true)),
                Some(Cue::Strike { crit: true, .. })
            ));
            assert_eq!(event(v, &Event::Downed { who: you }), Some(Cue::Fall));
            assert!(matches!(
                event(v, &Event::Downed { who: them }),
                Some(Cue::Down { .. })
            ));
            assert_eq!(event(v, &Event::Revived { who: you }), Some(Cue::Rise));
            assert_eq!(event(v, &Event::Revived { who: them }), None);
            assert_eq!(
                event(v, &Event::LevelUp { who: you, level: 2 }),
                Some(Cue::LevelUp)
            );
            assert_eq!(event(v, &Event::LevelUp { who: them, level: 2 }), None);
            assert_eq!(event(v, &Event::Slain { town: 1 }), Some(Cue::GateOpen));
        });
    }

    #[test]
    fn a_beast_falling_is_the_blow_not_a_lament() {
        with_view(vec![beast(2, Species::Wolf, 3.0)], |v| {
            assert_eq!(event(v, &Event::Downed { who: ActorId(2) }), None);
        });
    }

    #[test]
    fn every_patch_makes_a_sound() {
        let all = [
            Cue::Strike { near: 1.0, crit: false },
            Cue::Strike { near: 1.0, crit: true },
            Cue::Hurt,
            Cue::Whiff { near: 1.0 },
            Cue::Heal,
            Cue::Cast { near: 1.0 },
            Cue::Boom { near: 1.0 },
            Cue::Fall,
            Cue::Down { near: 1.0 },
            Cue::Rise,
            Cue::LevelUp,
            Cue::GateOpen,
            Cue::Saved,
        ];
        for c in all {
            assert!(!c.patch().is_empty(), "{}", c.name());
            for t in c.patch() {
                assert!(
                    t.gain > 0.0 && t.gain <= 0.5 && t.dur_s > t.attack_s,
                    "{}",
                    c.name()
                );
                assert!(t.wave == Wave::Noise || t.from_hz > 0.0 && t.to_hz > 0.0);
            }
        }
    }
}
