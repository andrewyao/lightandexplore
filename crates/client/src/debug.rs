//! `window.__lightandexplore`, for automated browser checks.
//!
//! - `state()` plain JSON, shaped by `client::probe`.
//! - `input(fwd, strafe, yaw, attack)` steers in place of the keyboard and
//!   mouse until `release()`.
//! - `skill(n)` uses skill 1 to 3 on the next tick.
//! - `jump()` jumps on the next tick.
//! - `act(json)` sends an `Action`, written as serde JSON, e.g.
//!   `'{"Ask":{"to":1,"way":"Run"}}'` or `'{"Drink":"Health"}'`.
//! - `interact()` is F; `leave()` leaves for the home page.
//! - `audio()` the music's mood, the last cues heard, and whether sound and
//!   music are on, as JSON.

use client::input::Script;
use client::probe;
use game::{Action, Vec2};
use js_sys::{JSON, Object, Reflect};
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;

use crate::play::{Shared, now_ms};

fn state(sh: &Shared) -> JsValue {
    let p = sh.borrow();
    let view = p.session.replica().map(|r| r.view(now_ms()));
    let probe = probe::probe(view.as_ref(), p.controls.intent().1, &p.gpu_status);
    let json = serde_json::to_string(&probe).unwrap_or_default();
    JSON::parse(&json).unwrap_or(JsValue::NULL)
}

fn set(target: &Object, name: &str, f: &JsValue) {
    let _ = Reflect::set(target, &JsValue::from_str(name), f);
}

pub fn install(sh: &Shared) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let hook = Object::new();

    let s = sh.clone();
    let c = Closure::<dyn Fn() -> JsValue>::new(move || state(&s));
    set(&hook, "state", c.as_ref());
    c.forget();

    let s = sh.clone();
    let c = Closure::<dyn Fn(f64, f64, f64, JsValue)>::new(
        move |fwd: f64, strafe: f64, yaw: f64, attack: JsValue| {
            s.borrow_mut().controls.script(Some(Script {
                mv: Vec2::new(fwd as f32, strafe as f32),
                yaw: yaw as f32,
                attack: attack.is_truthy(),
            }));
        },
    );
    set(&hook, "input", c.as_ref());
    c.forget();

    let s = sh.clone();
    let c = Closure::<dyn Fn()>::new(move || s.borrow_mut().controls.script(None));
    set(&hook, "release", c.as_ref());
    c.forget();

    let s = sh.clone();
    let c = Closure::<dyn Fn(f64)>::new(move |n: f64| s.borrow_mut().controls.skill(n as u8));
    set(&hook, "skill", c.as_ref());
    c.forget();

    let s = sh.clone();
    let c = Closure::<dyn Fn()>::new(move || s.borrow_mut().controls.jump());
    set(&hook, "jump", c.as_ref());
    c.forget();

    let s = sh.clone();
    let c = Closure::<dyn Fn(String) -> bool>::new(move |json: String| {
        match serde_json::from_str::<Action>(&json) {
            Ok(a) => {
                s.borrow().act(a);
                true
            }
            Err(_) => false,
        }
    });
    set(&hook, "act", c.as_ref());
    c.forget();

    let s = sh.clone();
    let c = Closure::<dyn Fn()>::new(move || s.borrow_mut().interact());
    set(&hook, "interact", c.as_ref());
    c.forget();

    let s = sh.clone();
    let c = Closure::<dyn Fn() -> JsValue>::new(move || {
        let p = s.borrow();
        let json = serde_json::json!({
            "mood": p.audio.mood().map(|m| m.name()),
            "heard": p.audio.heard(),
            "sound": p.audio.sound_on(),
            "music": p.audio.music_on(),
        });
        JSON::parse(&json.to_string()).unwrap_or(JsValue::NULL)
    });
    set(&hook, "audio", c.as_ref());
    c.forget();

    let s = sh.clone();
    let c = Closure::<dyn Fn()>::new(move || crate::play::leave_room(&s));
    set(&hook, "leave", c.as_ref());
    c.forget();

    set(&window, "__lightandexplore", &hook);
}
