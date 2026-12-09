//! Web Audio: plays `client::sound` cues and schedules `client::music`
//! bars, each through its own bus so sound and music switch off apart. The
//! context starts on the first key or pointer press, because browsers keep
//! audio silent until a gesture. Anything Web Audio refuses leaves the game
//! silent, never broken.

use std::collections::VecDeque;

use client::music::{self, Conductor, Mood};
use client::sound::{Cue, Tone, Wave};
use wasm_bindgen::JsValue;
use web_sys::{
    AudioBuffer, AudioContext, AudioContextState, AudioNode, AudioScheduledSourceNode,
    BiquadFilterType, GainNode, OscillatorType,
};

use crate::store;

const HEARD: usize = 32;
const MASTER: f32 = 0.8;
const SFX: f32 = 0.9;
const MUSIC: f32 = 0.35;
/// Bars are scheduled this far ahead of the audio clock, so a late frame
/// does not leave a gap.
const LOOKAHEAD_S: f64 = 0.2;
const SILENT: f32 = 0.0001;
/// How fast a bus fades when switched, in seconds to most of the way.
const FADE_S: f64 = 0.08;

#[derive(Debug)]
struct Out {
    ctx: AudioContext,
    sfx: GainNode,
    music: GainNode,
    noise: AudioBuffer,
}

fn bus(ctx: &AudioContext, gain: f32, to: &AudioNode) -> Result<GainNode, JsValue> {
    let g = ctx.create_gain()?;
    g.gain().set_value(gain);
    g.connect_with_audio_node(to)?;
    Ok(g)
}

/// One second of white noise, from a fixed LCG: the shell needs no
/// randomness for it to sound random.
fn noise(ctx: &AudioContext) -> Result<AudioBuffer, JsValue> {
    let rate = ctx.sample_rate();
    let len = rate as u32;
    let mut x: u32 = 0x9e37_79b9;
    let samples: Vec<f32> = (0..len)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 8) as f32 / (1u32 << 23) as f32 - 1.0
        })
        .collect();
    let buf = ctx.create_buffer(1, len, rate)?;
    buf.copy_to_channel(&samples, 0)?;
    Ok(buf)
}

fn level(on: bool, full: f32) -> f32 {
    if on { full } else { 0.0 }
}

impl Out {
    fn new(sound: bool, music: bool) -> Result<Out, JsValue> {
        let ctx = AudioContext::new()?;
        let master = bus(&ctx, MASTER, &ctx.destination())?;
        let sfx = bus(&ctx, level(sound, SFX), &master)?;
        let music = bus(&ctx, level(music, MUSIC), &master)?;
        let noise = noise(&ctx)?;
        Ok(Out {
            ctx,
            sfx,
            music,
            noise,
        })
    }

    fn fade(&self, bus: &GainNode, to: f32) {
        let _ = bus
            .gain()
            .set_target_at_time(to, self.ctx.current_time(), FADE_S);
    }

    fn play(&self, t: &Tone, start: f64, level: f32, to: &GainNode) -> Result<(), JsValue> {
        let ctx = &self.ctx;
        let dur = f64::from(t.dur_s.max(0.01));
        let t0 = start + f64::from(t.at_s);
        let end = t0 + dur;
        let env = ctx.create_gain()?;
        let g = env.gain();
        g.set_value_at_time(0.0, t0)?;
        let attack = f64::from(t.attack_s).clamp(0.001, dur * 0.9);
        g.linear_ramp_to_value_at_time((t.gain * level).max(SILENT), t0 + attack)?;
        g.exponential_ramp_to_value_at_time(SILENT, end)?;
        env.connect_with_audio_node(to)?;
        let into: AudioNode = match t.lowpass_hz {
            Some(hz) => {
                let f = ctx.create_biquad_filter()?;
                f.set_type(BiquadFilterType::Lowpass);
                f.frequency().set_value(hz);
                f.connect_with_audio_node(&env)?;
                f.into()
            }
            None => env.into(),
        };
        let src: AudioScheduledSourceNode = match t.wave {
            Wave::Noise => {
                let s = ctx.create_buffer_source()?;
                s.set_buffer(Some(&self.noise));
                s.set_loop(true);
                s.into()
            }
            wave => {
                let o = ctx.create_oscillator()?;
                o.set_type(match wave {
                    Wave::Triangle => OscillatorType::Triangle,
                    Wave::Square => OscillatorType::Square,
                    Wave::Saw => OscillatorType::Sawtooth,
                    Wave::Sine | Wave::Noise => OscillatorType::Sine,
                });
                let f = o.frequency();
                f.set_value_at_time(t.from_hz.max(1.0), t0)?;
                if t.to_hz != t.from_hz {
                    f.exponential_ramp_to_value_at_time(t.to_hz.max(1.0), end)?;
                }
                o.into()
            }
        };
        src.connect_with_audio_node(&into)?;
        src.start_with_when(t0)?;
        src.stop_with_when(end + 0.05)?;
        Ok(())
    }
}

#[derive(Debug)]
pub struct Audio {
    out: Option<Out>,
    sound: bool,
    music: bool,
    mood: Option<Mood>,
    conductor: Conductor,
    heard: VecDeque<&'static str>,
}

impl Audio {
    pub fn new() -> Audio {
        Audio {
            out: None,
            sound: store::sound_on(),
            music: store::music_on(),
            mood: None,
            conductor: Conductor::default(),
            heard: VecDeque::with_capacity(HEARD),
        }
    }

    /// Starts or resumes the context. Call from a user gesture.
    pub fn wake(&mut self) {
        if self.out.is_none() {
            self.out = Out::new(self.sound, self.music).ok();
        }
        if let Some(o) = &self.out
            && o.ctx.state() == AudioContextState::Suspended
        {
            let _ = o.ctx.resume();
        }
    }

    /// The output, if it is running. A suspended context's clock stands
    /// still, so what is scheduled on it would all sound at once when it
    /// resumes.
    fn live(&self) -> Option<&Out> {
        self.out
            .as_ref()
            .filter(|o| o.ctx.state() == AudioContextState::Running)
    }

    pub fn sound_on(&self) -> bool {
        self.sound
    }

    pub fn music_on(&self) -> bool {
        self.music
    }

    pub fn set_sound(&mut self, on: bool) {
        self.sound = on;
        store::set_sound_on(on);
        if let Some(o) = &self.out {
            o.fade(&o.sfx, level(on, SFX));
        }
    }

    pub fn set_music(&mut self, on: bool) {
        self.music = on;
        store::set_music_on(on);
        if let Some(o) = &self.out {
            o.fade(&o.music, level(on, MUSIC));
        }
        self.conductor.reset();
    }

    /// Plays `cue` now. It is recorded for `heard` even while silent.
    pub fn play(&mut self, cue: Cue) {
        if self.heard.len() == HEARD {
            self.heard.pop_front();
        }
        self.heard.push_back(cue.name());
        let Some(o) = self.live().filter(|_| self.sound) else {
            return;
        };
        let now = o.ctx.current_time() + 0.01;
        for t in cue.patch() {
            let _ = o.play(t, now, cue.level(), &o.sfx);
        }
    }

    /// Keeps the music scheduled ahead in `mood`; call every frame. A new
    /// mood starts at the next bar, its pads swelling over the last bar's
    /// tails.
    pub fn music(&mut self, mood: Mood) {
        self.mood = Some(mood);
        let Some(o) = self.out.as_ref().filter(|o| {
            self.music && o.ctx.state() == AudioContextState::Running
        }) else {
            return;
        };
        let Some(due) = self.conductor.tick(mood, o.ctx.current_time(), LOOKAHEAD_S) else {
            return;
        };
        for note in music::bar(mood, due.bar) {
            for t in music::tones(&note, due.beat_s) {
                let _ = o.play(&t, due.start, 1.0, &o.music);
            }
        }
    }

    /// The names of the last cues played, oldest first.
    pub fn heard(&self) -> Vec<&'static str> {
        self.heard.iter().copied().collect()
    }

    pub fn mood(&self) -> Option<Mood> {
        self.mood
    }
}
