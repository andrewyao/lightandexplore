//! The game's speakers: `client::sound` cues and `client::music` bars,
//! played through lightaudio's mixer, with sound and music switched apart.

use std::collections::VecDeque;

use client::music::{self, Mood};
use client::sound::Cue;
use lightaudio::web::Mixer;

const HEARD: usize = 32;

/// Names the sound and music switches' keys in `localStorage`.
pub const APP: &str = "lightandexplore";

#[derive(Debug)]
pub struct Audio {
    mixer: Mixer,
    mood: Option<Mood>,
    heard: VecDeque<&'static str>,
}

impl Audio {
    pub fn new() -> Audio {
        Audio {
            mixer: Mixer::new(APP),
            mood: None,
            heard: VecDeque::with_capacity(HEARD),
        }
    }

    /// Starts or resumes the context. Call from a user gesture.
    pub fn wake(&mut self) {
        self.mixer.wake();
    }

    pub fn sound_on(&self) -> bool {
        self.mixer.sound_on()
    }

    pub fn music_on(&self) -> bool {
        self.mixer.music_on()
    }

    pub fn set_sound(&mut self, on: bool) {
        self.mixer.set_sound(on);
    }

    pub fn set_music(&mut self, on: bool) {
        self.mixer.set_music(on);
    }

    /// Plays `cue` now. It is recorded for `heard` even while silent.
    pub fn play(&mut self, cue: Cue) {
        if self.heard.len() == HEARD {
            self.heard.pop_front();
        }
        self.heard.push_back(cue.name());
        self.mixer.play(cue.patch(), cue.level());
    }

    /// Keeps the music scheduled ahead in `mood`; call every frame. A new
    /// mood starts at the next bar, its pads swelling over the last bar's
    /// tails.
    pub fn music(&mut self, mood: Mood) {
        self.mood = Some(mood);
        self.mixer.music(mood.bpm(), |bar| music::bar(mood, bar));
    }

    /// The names of the last cues played, oldest first.
    pub fn heard(&self) -> Vec<&'static str> {
        self.heard.iter().copied().collect()
    }

    pub fn mood(&self) -> Option<Mood> {
        self.mood
    }
}
