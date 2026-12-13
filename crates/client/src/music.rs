//! Background music whose intensity follows the danger around you: a bar at
//! a time, made of notes drawn deterministically from the bar's index, each
//! note a few `sound::Tone`s for the shell to play.

use game::{ActorState, Look, Vec2, ViewState, flag};

pub use lightaudio::music::{BEATS_PER_BAR, Conductor, Due, Note, Voice, tones};
use lightaudio::music::{IN, MAJOR, MINOR};
use crate::ui;

/// What the music plays. `Wild` to `Boss` is a ladder of rising danger.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Mood {
    /// Safe inside a town.
    Town,
    /// Out on the road with nothing hunting you.
    Wild,
    /// Something that bites is close enough to notice you.
    Wary,
    /// Beasts are on you.
    Battle,
    /// A guardian is engaged.
    Boss,
    /// You are down.
    Fallen,
}

/// A hostile beast this close turns the music wary: a little past the
/// widest distance a beast notices a hero from.
pub const WARY_NEAR: f32 = 22.0;
/// A hostile beast this close means a fight.
pub const BATTLE_NEAR: f32 = 8.0;
/// This many hostile beasts within `WARY_NEAR` are a fight however far.
pub const PACK: usize = 3;

/// A live beast that attacks heroes.
fn hostile(a: &ActorState) -> bool {
    match a.look {
        Look::Beast(s) => !a.downed() && !s.spec().timid,
        _ => false,
    }
}

impl Mood {
    /// The mood for `view`, before smoothing.
    pub fn of(view: &ViewState<'_>) -> Mood {
        let Some(me) = view.me else {
            return Mood::Wild;
        };
        if me.downed() || view.vitals.is_some_and(|v| v.downed.is_some()) {
            Mood::Fallen
        } else if ui::guardian(view).is_some() {
            Mood::Boss
        } else if ui::in_town(view).is_some() {
            Mood::Town
        } else {
            Mood::threat(me.body.pos, me.flags & flag::HURT != 0, &view.others)
        }
    }

    /// The danger out in the wild at `at` from `others`.
    pub fn threat(at: Vec2, hurt: bool, others: &[ActorState]) -> Mood {
        let near: Vec<f32> = others
            .iter()
            .filter(|a| hostile(a))
            .map(|a| a.body.pos.distance(at))
            .filter(|&d| d < WARY_NEAR)
            .collect();
        if near.is_empty() {
            Mood::Wild
        } else if hurt || near.len() >= PACK || near.iter().any(|&d| d < BATTLE_NEAR) {
            Mood::Battle
        } else {
            Mood::Wary
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mood::Town => "town",
            Mood::Wild => "wild",
            Mood::Wary => "wary",
            Mood::Battle => "battle",
            Mood::Boss => "boss",
            Mood::Fallen => "fallen",
        }
    }

    /// The rung on the danger ladder, for the moods on it.
    fn rung(self) -> Option<u8> {
        match self {
            Mood::Wild => Some(0),
            Mood::Wary => Some(1),
            Mood::Battle => Some(2),
            Mood::Boss => Some(3),
            Mood::Town | Mood::Fallen => None,
        }
    }

    fn style(self) -> &'static Style {
        match self {
            Mood::Town => &TOWN,
            Mood::Wild => &WILD,
            Mood::Wary => &WARY,
            Mood::Battle => &BATTLE,
            Mood::Boss => &BOSS,
            Mood::Fallen => &FALLEN,
        }
    }

    pub fn bpm(self) -> f32 {
        self.style().bpm
    }
}

/// Danger lingers this long after it passes before the music calms.
pub const CALM_AFTER_MS: f64 = 4000.0;

/// Smooths the raw mood: danger rising is heard at once, danger falling
/// only once it has stayed lower for `CALM_AFTER_MS`, so a beast pacing at
/// the edge of range does not flip the music back and forth.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Intensity {
    /// The mood playing and the last time the raw mood was at least as
    /// dangerous.
    now: Option<(Mood, f64)>,
}

impl Intensity {
    pub fn settle(&mut self, raw: Mood, now_ms: f64) -> Mood {
        let mood = match self.now {
            Some((cur, held)) if matches!((raw.rung(), cur.rung()), (Some(r), Some(c)) if r < c) && now_ms - held < CALM_AFTER_MS => {
                return cur;
            }
            _ => raw,
        };
        self.now = Some((mood, now_ms));
        mood
    }
}

/// How one mood plays: a five-note scale over `root`, a chord per bar
/// cycling through `chords` (scale degrees), a melody that plays each
/// eighth with probability `density`, bass on `bass_beats`, and `pulse`
/// percussive ticks a bar, evenly spaced (0, 4, or 8).
#[derive(Debug)]
struct Style {
    bpm: f32,
    root: u8,
    scale: [u8; 5],
    chords: [u8; 4],
    density: f32,
    bass_beats: &'static [f32],
    pulse: u8,
}

const TOWN: Style = Style {
    bpm: 72.0,
    root: 60,
    scale: MAJOR,
    chords: [0, 3, 4, 0],
    density: 0.25,
    bass_beats: &[0.0],
    pulse: 0,
};
const WILD: Style = Style {
    bpm: 84.0,
    root: 62,
    scale: MINOR,
    chords: [0, 2, 3, 1],
    density: 0.3,
    bass_beats: &[0.0, 2.0],
    pulse: 0,
};
const WARY: Style = Style {
    bpm: 100.0,
    root: 57,
    scale: MINOR,
    chords: [0, 0, 3, 2],
    density: 0.4,
    bass_beats: &[0.0, 1.5, 2.0],
    pulse: 4,
};
const BATTLE: Style = Style {
    bpm: 126.0,
    root: 52,
    scale: IN,
    chords: [0, 0, 1, 3],
    density: 0.5,
    bass_beats: &[0.0, 1.0, 2.0, 3.0],
    pulse: 8,
};
const BOSS: Style = Style {
    bpm: 140.0,
    root: 50,
    scale: IN,
    chords: [0, 1, 0, 3],
    density: 0.6,
    bass_beats: &[0.0, 0.5, 1.0, 2.0, 2.5, 3.0],
    pulse: 8,
};
const FALLEN: Style = Style {
    bpm: 60.0,
    root: 57,
    scale: MINOR,
    chords: [0, 3, 0, 4],
    density: 0.1,
    bass_beats: &[0.0],
    pulse: 0,
};

const PAD_GAIN: f32 = 0.05;
const PLUCK_GAIN: f32 = 0.06;
const BASS_GAIN: f32 = 0.08;
const TICK_GAIN: f32 = 0.025;

/// A small integer hash, so a bar's notes follow from its index alone.
fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

impl Style {
    /// The midi note `degree` steps up the scale from the root.
    fn degree(&self, degree: u8) -> u8 {
        let octave = degree / 5;
        self.root + self.scale[usize::from(degree % 5)] + 12 * octave
    }
}

/// The notes of bar `index` in `mood`, each starting within the bar.
pub fn bar(mood: Mood, index: u32) -> Vec<Note> {
    let s = mood.style();
    let chord = s.chords[index as usize % s.chords.len()];
    let mut notes: Vec<Note> = [0, 2, 4]
        .into_iter()
        .map(|step| Note {
            at_beat: 0.0,
            beats: BEATS_PER_BAR,
            midi: s.degree(chord + step),
            voice: Voice::Pad,
            gain: PAD_GAIN,
        })
        .collect();
    notes.extend(s.bass_beats.iter().map(|&at_beat| Note {
        at_beat,
        beats: 0.5,
        midi: s.degree(chord) - 12,
        voice: Voice::Bass,
        gain: BASS_GAIN,
    }));
    let seed = hash(index.wrapping_mul(31).wrapping_add(mood as u32));
    for eighth in 0..8u8 {
        let h = hash(seed ^ u32::from(eighth));
        if (h % 1000) as f32 / 1000.0 < s.density {
            let step = ((h >> 10) % 5) as u8;
            notes.push(Note {
                at_beat: f32::from(eighth) * 0.5,
                beats: 0.5,
                midi: s.degree(chord + 5 + step),
                voice: Voice::Pluck,
                gain: PLUCK_GAIN,
            });
        }
        if s.pulse > 0 && eighth % (8 / s.pulse) == 0 {
            let accent = if eighth % 2 == 0 { 1.0 } else { 0.6 };
            notes.push(Note {
                at_beat: f32::from(eighth) * 0.5,
                beats: 0.25,
                midi: 0,
                voice: Voice::Tick,
                gain: TICK_GAIN * accent,
            });
        }
    }
    notes
}

#[cfg(test)]
mod tests {
    use game::beast::Species;

    use super::*;
    use crate::sound::tests::{beast, hero, with_view};

    const ALL: [Mood; 6] = [Mood::Town, Mood::Wild, Mood::Wary, Mood::Battle, Mood::Boss, Mood::Fallen];
    const LADDER: [Mood; 4] = [Mood::Wild, Mood::Wary, Mood::Battle, Mood::Boss];

    #[test]
    fn a_bar_is_the_same_every_time_it_is_asked_for() {
        for mood in ALL {
            for i in 0..16 {
                assert_eq!(bar(mood, i), bar(mood, i));
            }
        }
        let melody = |i| bar(Mood::Wild, i).into_iter().filter(|n| n.voice == Voice::Pluck).collect::<Vec<_>>();
        assert!((0..8).any(|i| melody(i) != melody(i + 1)), "the melody moves");
    }

    #[test]
    fn every_note_starts_in_its_bar_in_a_playable_range() {
        for mood in ALL {
            for i in 0..64 {
                for n in bar(mood, i) {
                    assert!((0.0..BEATS_PER_BAR).contains(&n.at_beat));
                    assert!(n.at_beat + n.beats <= BEATS_PER_BAR);
                    assert!(n.voice == Voice::Tick || (28..=96).contains(&n.midi));
                    assert!(n.gain > 0.0 && n.gain <= 0.1, "quiet under the effects");
                }
            }
        }
    }

    fn per_bar(mood: Mood, voice: Voice) -> f32 {
        let n: usize = (0..64).map(|i| bar(mood, i).iter().filter(|n| n.voice == voice).count()).sum();
        n as f32 / 64.0
    }

    #[test]
    fn each_rung_of_danger_is_faster_busier_and_heavier() {
        for w in LADDER.windows(2) {
            let (calm, hot) = (w[0], w[1]);
            assert!(hot.bpm() > calm.bpm(), "{calm:?} {hot:?}");
            assert!(per_bar(hot, Voice::Pluck) > per_bar(calm, Voice::Pluck));
            assert!(per_bar(hot, Voice::Bass) > per_bar(calm, Voice::Bass));
            assert!(per_bar(hot, Voice::Tick) >= per_bar(calm, Voice::Tick));
        }
        assert_eq!(per_bar(Mood::Wild, Voice::Tick), 0.0);
        assert_eq!(per_bar(Mood::Battle, Voice::Tick), 8.0);
        assert!(Mood::Town.bpm() < Mood::Wild.bpm());
    }

    #[test]
    fn hostile_beasts_raise_the_danger_with_nearness_and_numbers() {
        let at = Vec2::new(0.0, 0.0);
        let wolf = |id, x| beast(id, Species::Wolf, x);
        assert_eq!(Mood::threat(at, false, &[]), Mood::Wild);
        assert_eq!(Mood::threat(at, false, &[wolf(2, WARY_NEAR + 1.0)]), Mood::Wild);
        assert_eq!(Mood::threat(at, false, &[wolf(2, 15.0)]), Mood::Wary);
        assert_eq!(Mood::threat(at, true, &[wolf(2, 15.0)]), Mood::Battle);
        assert_eq!(Mood::threat(at, false, &[wolf(2, 5.0)]), Mood::Battle);
        let pack = [wolf(2, 15.0), wolf(3, 16.0), wolf(4, 18.0)];
        assert_eq!(Mood::threat(at, false, &pack), Mood::Battle);
    }

    #[test]
    fn deer_heroes_and_fallen_beasts_are_no_danger() {
        let at = Vec2::new(0.0, 0.0);
        let mut dead = beast(2, Species::Wolf, 2.0);
        dead.flags = flag::DOWNED;
        let others = [beast(3, Species::Deer, 2.0), hero(4, 2.0), dead];
        assert_eq!(Mood::threat(at, false, &others), Mood::Wild);
    }

    #[test]
    fn the_mood_follows_the_view() {
        assert_eq!(with_view(vec![beast(2, Species::Wolf, 5.0)], Mood::of), Mood::Battle);
        assert_eq!(with_view(vec![beast(2, Species::Guardian, 5.0)], Mood::of), Mood::Boss);
        assert_eq!(with_view(Vec::new(), Mood::of), Mood::Wild);
    }

    #[test]
    fn danger_is_heard_at_once_and_calm_only_once_it_holds() {
        let mut i = Intensity::default();
        assert_eq!(i.settle(Mood::Wild, 0.0), Mood::Wild);
        assert_eq!(i.settle(Mood::Battle, 100.0), Mood::Battle);
        assert_eq!(i.settle(Mood::Wary, 200.0), Mood::Battle);
        assert_eq!(i.settle(Mood::Battle, 3000.0), Mood::Battle, "it came back");
        assert_eq!(i.settle(Mood::Wild, 3100.0), Mood::Battle);
        assert_eq!(i.settle(Mood::Wild, 3000.0 + CALM_AFTER_MS), Mood::Wild);
        assert_eq!(i.settle(Mood::Boss, 7100.0), Mood::Boss);
        assert_eq!(i.settle(Mood::Town, 7200.0), Mood::Town, "a town is safe now");
        assert_eq!(i.settle(Mood::Fallen, 7300.0), Mood::Fallen);
        assert_eq!(i.settle(Mood::Wild, 7400.0), Mood::Wild, "back on your feet");
    }

    #[test]
    fn a_pad_rings_into_the_next_bar() {
        let beat_s = 60.0 / Mood::Wild.bpm();
        let pad = bar(Mood::Wild, 0).into_iter().find(|n| n.voice == Voice::Pad).map(|n| tones(&n, beat_s));
        let bar_s = BEATS_PER_BAR * beat_s;
        assert!(pad.is_some_and(|t| t.iter().all(|t| t.at_s + t.dur_s > bar_s)));
    }
}
