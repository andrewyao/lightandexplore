//! What the player wants each tick: W/S walk forward and back, A/D (or the
//! arrow keys, or the mouse) turn, Q/E strafe, Space jumps, the left button
//! attacks, and 1 to 3 use skills. A fixed 50 ms clock says how many ticks are due.
//!
//! `mv.x` is forward and `mv.y` strafe-right, as `game::Input` reads them.

use std::f32::consts::{PI, TAU};

use game::Vec2;

pub const TICK_MS: f64 = 50.0;
const MAX_CATCH_UP: u32 = 4;
/// Radians of turn per CSS pixel of mouse travel.
const TURN_PER_PX: f32 = 0.004;
/// Radians per second the arrow keys turn.
const KEY_TURN_RATE: f32 = 2.6;
const MAX_SPIN_MS: f64 = 100.0;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Forward,
    Back,
    Left,
    Right,
    TurnLeft,
    TurnRight,
}

impl Key {
    /// From `KeyboardEvent.code`, which names the physical key, so WASD
    /// works on any layout.
    pub fn of_code(code: &str) -> Option<Key> {
        Some(match code {
            "KeyW" | "ArrowUp" => Key::Forward,
            "KeyS" | "ArrowDown" => Key::Back,
            "KeyQ" => Key::Left,
            "KeyE" => Key::Right,
            "KeyA" | "ArrowLeft" => Key::TurnLeft,
            "KeyD" | "ArrowRight" => Key::TurnRight,
            _ => return None,
        })
    }
}

/// A test or debug hook steering in place of the keyboard and mouse.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Script {
    pub mv: Vec2,
    pub yaw: f32,
    pub attack: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Controls {
    held: [bool; 6],
    yaw: f32,
    look: f32,
    attack_held: bool,
    /// A click shorter than a tick still attacks once.
    attack_queued: bool,
    /// A skill key pressed and not yet sent.
    skill: u8,
    /// Space pressed and not yet sent.
    jump_queued: bool,
    stick: Option<Vec2>,
    spun_ms: Option<f64>,
    script: Option<Script>,
}

impl Controls {
    pub fn key(&mut self, key: Key, down: bool) {
        self.held[key as usize] = down;
    }

    pub fn release_keys(&mut self) {
        self.held = [false; 6];
        self.attack_held = false;
        self.attack_queued = false;
        self.jump_queued = false;
        self.stick = None;
    }

    pub fn attack(&mut self, down: bool) {
        self.attack_queued |= down;
        self.attack_held = down;
    }

    /// Whether this tick attacks. Consumes a click.
    pub fn take_attack(&mut self) -> bool {
        if let Some(s) = self.script {
            return s.attack;
        }
        let a = self.attack_held || self.attack_queued;
        self.attack_queued = false;
        a
    }

    pub fn jump(&mut self) {
        self.jump_queued = true;
    }

    /// Whether this tick jumps. Consumes the press.
    pub fn take_jump(&mut self) -> bool {
        std::mem::take(&mut self.jump_queued)
    }

    /// Skill `n`, 1 to 3, goes out with the next tick.
    pub fn skill(&mut self, n: u8) {
        if (1..=3).contains(&n) {
            self.skill = n;
        }
    }

    pub fn take_skill(&mut self) -> u8 {
        std::mem::take(&mut self.skill)
    }

    /// Turns by held arrow keys for the time since the last call.
    pub fn spin(&mut self, now_ms: f64) {
        let dt_ms = self
            .spun_ms
            .map_or(0.0, |last| (now_ms - last).clamp(0.0, MAX_SPIN_MS));
        self.spun_ms = Some(now_ms);
        if self.script.is_some() {
            return;
        }
        let right = self.axis(Key::TurnRight, Key::TurnLeft);
        if right != 0.0 {
            self.set_yaw(self.yaw - right * KEY_TURN_RATE * (dt_ms / 1000.0) as f32);
        }
    }

    fn axis(&self, pos: Key, neg: Key) -> f32 {
        f32::from(u8::from(self.held[pos as usize])) - f32::from(u8::from(self.held[neg as usize]))
    }

    /// Mouse travel to the right turns right, and up looks up.
    pub fn turn(&mut self, dx_px: f64, dy_px: f64) {
        self.set_yaw(self.yaw - dx_px as f32 * TURN_PER_PX);
        self.look = (self.look - dy_px as f32 * TURN_PER_PX)
            .clamp(engine::camera::LOOK_DOWN, engine::camera::LOOK_UP);
    }

    pub fn look(&self) -> f32 {
        self.look
    }

    pub fn yaw(&self) -> f32 {
        self.yaw
    }

    pub fn set_yaw(&mut self, yaw: f32) {
        self.yaw = if (-PI..=PI).contains(&yaw) {
            yaw
        } else {
            (yaw + PI).rem_euclid(TAU) - PI
        };
    }

    pub fn script(&mut self, script: Option<Script>) {
        if let Some(s) = script {
            self.set_yaw(s.yaw);
        }
        self.script = script;
    }

    pub fn scripted(&self) -> bool {
        self.script.is_some()
    }

    pub fn stick(&mut self, mv: Option<Vec2>) {
        self.stick = mv;
    }

    /// This tick's `(mv, yaw)`: a script's, else the touch stick's, else
    /// the keys'.
    pub fn intent(&self) -> (Vec2, f32) {
        if let Some(s) = self.script {
            return (s.mv, s.yaw);
        }
        if let Some(mv) = self.stick {
            return (mv, self.yaw);
        }
        let mv = Vec2::new(
            self.axis(Key::Forward, Key::Back),
            self.axis(Key::Right, Key::Left),
        );
        let len = mv.length();
        (if len > 1.0 { mv * (1.0 / len) } else { mv }, self.yaw)
    }
}

/// A fixed-step clock: across calls, one tick per 50 ms elapsed.
#[derive(Clone, Debug, Default)]
pub struct Ticker {
    next_ms: Option<f64>,
}

impl Ticker {
    pub fn due(&mut self, now_ms: f64) -> u32 {
        let next = *self.next_ms.get_or_insert(now_ms);
        if now_ms < next {
            return 0;
        }
        let owed = ((now_ms - next) / TICK_MS) as u32 + 1;
        let n = owed.min(MAX_CATCH_UP);
        self.next_ms = Some(if owed > MAX_CATCH_UP {
            now_ms + TICK_MS
        } else {
            next + f64::from(n) * TICK_MS
        });
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_and_d_turn_and_q_and_e_strafe() {
        assert_eq!(Key::of_code("KeyA"), Some(Key::TurnLeft));
        assert_eq!(Key::of_code("KeyD"), Some(Key::TurnRight));
        assert_eq!(Key::of_code("KeyQ"), Some(Key::Left));
        assert_eq!(Key::of_code("KeyE"), Some(Key::Right));
        let mut c = Controls::default();
        c.key(Key::TurnRight, true);
        c.spin(0.0);
        c.spin(100.0);
        assert!(c.yaw() < 0.0, "D turns right");
        assert_eq!(c.intent().0, Vec2::ZERO, "turning alone does not walk");
    }

    #[test]
    fn wasd_walks_and_strafes_and_diagonals_are_not_faster() {
        let mut c = Controls::default();
        c.key(Key::Forward, true);
        assert_eq!(c.intent().0, Vec2::new(1.0, 0.0));
        c.key(Key::Right, true);
        assert!((c.intent().0.length() - 1.0).abs() < 1e-5);
        c.release_keys();
        assert_eq!(c.intent().0, Vec2::ZERO);
    }

    #[test]
    fn a_click_attacks_for_one_tick_and_a_hold_keeps_attacking() {
        let mut c = Controls::default();
        c.attack(true);
        c.attack(false);
        assert!(c.take_attack());
        assert!(!c.take_attack());
        c.attack(true);
        assert!(c.take_attack());
        assert!(c.take_attack());
    }

    #[test]
    fn a_jump_goes_out_once_per_press_and_never_attacks() {
        let mut c = Controls::default();
        c.jump();
        assert!(!c.take_attack());
        assert!(c.take_jump());
        assert!(!c.take_jump());
    }

    #[test]
    fn a_skill_key_goes_out_once() {
        let mut c = Controls::default();
        c.skill(2);
        assert_eq!(c.take_skill(), 2);
        assert_eq!(c.take_skill(), 0);
        c.skill(9);
        assert_eq!(c.take_skill(), 0);
    }

    #[test]
    fn the_ticker_pays_one_tick_per_50_ms_and_drops_long_debts() {
        let mut t = Ticker::default();
        assert_eq!(t.due(0.0), 1);
        assert_eq!(t.due(10.0), 0);
        assert_eq!(t.due(100.0), 2);
        assert_eq!(t.due(5000.0), MAX_CATCH_UP);
    }
}
