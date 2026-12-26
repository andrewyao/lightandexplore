//! Whose place in a room a tab may take back.
//!
//! After a dropped socket or a reload, the tab asks for the player it was by
//! its id. That id is only good in the room that gave it out. A room starts
//! over when its server restarts, and also when everyone has gone, it closes,
//! and somebody opens its link again. Then, and in one from before
//! `FIRST_PLAYER`, ids count up from one again, so the same id can be somebody
//! else's: taking it would hand this tab their hero, and the next save would
//! put that hero over its own. A `Seat` remembers enough of the room to tell
//! the two apart.

use game::{ActorId, FIRST_PLAYER, TICK_HZ, Tick};
use serde::{Deserialize, Serialize};

const TICK_MS: f64 = 1000.0 / TICK_HZ as f64;
/// How far off a room's start may seem when it is the same room.
const SAME_START_MS: f64 = 3000.0;
/// How much of each millisecond the start may move, as the two clocks drift.
const DRIFT: f64 = 0.001;

/// The place a tab holds, or held, in a room.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Seat {
    id: u32,
    /// Whose hero sits there.
    name: String,
    /// When the room started, by this browser's clock.
    start_ms: f64,
    /// The newest tick heard.
    tick: u32,
}

impl Seat {
    /// The room welcomed `name` as `id` at `tick`. `now_ms` is a wall clock,
    /// one that a reload does not reset.
    pub fn new(id: ActorId, name: &str, tick: Tick, now_ms: f64) -> Seat {
        Seat {
            id: id.0,
            name: name.to_owned(),
            start_ms: start(tick, now_ms),
            tick: tick.0,
        }
    }

    pub fn id(&self) -> ActorId {
        ActorId(self.id)
    }

    pub fn is_for(&self, id: ActorId, name: &str) -> bool {
        self.id == id.0 && self.name == name
    }

    /// Whether `id` can only ever have been one player's, in any room.
    pub fn is_unique(id: ActorId) -> bool {
        id.0 >= FIRST_PLAYER
    }

    /// Hears the room is at `tick`. True about once a second, when the seat is
    /// worth writing down again.
    pub fn hear(&mut self, tick: Tick, now_ms: f64) -> bool {
        // A frame can only arrive late, so the earliest start is the best.
        let since = f64::from(tick.0.saturating_sub(self.tick)) * TICK_MS;
        self.start_ms = start(tick, now_ms).min(self.start_ms + since * DRIFT);
        let second = tick.0 / TICK_HZ != self.tick / TICK_HZ;
        self.tick = tick.0;
        second
    }

    /// Whether the room that just welcomed this tab back into the seat, at
    /// `tick`, is the one that gave it out. When unsure, it is not: joining
    /// afresh costs a place on the road, the wrong seat costs a hero.
    pub fn is_ours(&self, tick: Tick, now_ms: f64) -> bool {
        if Seat::is_unique(self.id()) {
            return true;
        }
        let known_ms = f64::from(self.tick) * TICK_MS;
        let off = (start(tick, now_ms) - self.start_ms).abs();
        tick.0 >= self.tick && off < SAME_START_MS.min(known_ms / 2.0)
    }
}

fn start(tick: Tick, now_ms: f64) -> f64 {
    now_ms - f64::from(tick.0) * TICK_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tab that joined a room at its tick 100 and heard it up to `heard`,
    /// each frame 80 ms late. The room started at 1,000,000 ms.
    fn seated(heard: u32) -> Seat {
        let mut s = Seat::new(ActorId(1), "Ann", Tick(100), at(100) + 80.0);
        for t in 101..=heard {
            s.hear(Tick(t), at(t) + 80.0);
        }
        s
    }

    fn at(tick: u32) -> f64 {
        1_000_000.0 + f64::from(tick) * TICK_MS
    }

    #[test]
    fn a_tab_gets_its_seat_back_after_a_blip_a_reload_or_a_slow_frame() {
        let s = seated(400);
        for (away, late) in [(1, 80.0), (20, 80.0), (190, 80.0), (20, 1500.0)] {
            assert!(s.is_ours(Tick(400 + away), at(400 + away) + late), "{away} ticks away, {late} ms late");
        }
        let kept: Seat = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert!(kept.is_ours(Tick(420), at(420)));
    }

    #[test]
    fn a_seat_in_a_room_that_started_over_is_never_ours() {
        for heard in [101, 110, 200, 400, 5_000, 100_000] {
            let s = seated(heard);
            for down in [0, 1, 20, 200, 10_000] {
                for away in [0, 1, 10, 100, 1_000, 200_000] {
                    // The new room starts `down` ticks after the last one heard,
                    // and has run for `away`.
                    let now = at(heard + down + away);
                    for late in [0.0, 80.0, 1500.0] {
                        assert!(!s.is_ours(Tick(away), now + late), "heard {heard}, down {down}, away {away}, late {late}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_day_of_clock_drift_does_not_cost_the_seat() {
        let mut s = seated(200);
        let fast = |t: u32| at(200) + (at(t) - at(200)) * 1.0002;
        for t in 201..=24 * 3600 * TICK_HZ {
            s.hear(Tick(t), fast(t) + 80.0);
        }
        let back = 24 * 3600 * TICK_HZ + 40;
        assert!(s.is_ours(Tick(back), fast(back) + 80.0));
    }

    #[test]
    fn an_id_no_two_players_share_needs_no_check() {
        let id = ActorId(FIRST_PLAYER + 7);
        assert!(Seat::new(id, "Ann", Tick(5), 0.0).is_ours(Tick(1), 9e9));
    }

    #[test]
    fn a_seat_is_for_one_hero() {
        let s = seated(200);
        assert!(s.is_for(ActorId(1), "Ann"));
        assert!(!s.is_for(ActorId(1), "Ben"));
        assert!(!s.is_for(ActorId(2), "Ann"));
    }
}
