//! What this browser keeps between visits, in `localStorage`: your name,
//! your heroes by name, each room's world, and whether sound and music play.

use game::save::{CharacterSave, WorldSave};
use game::stats::Class;

const NAME: &str = "lightandexplore.name";
const CLASS: &str = "lightandexplore.class";
const SOUND: &str = "lightandexplore.sound";
const MUSIC: &str = "lightandexplore.music";
const LEARNED: &str = "lightandexplore.learned";

/// Moves what the game kept under its old name, `lightexplore`, to the
/// current keys, in both storages. Run once at start, before anything reads.
pub fn migrate() {
    let window = web_sys::window();
    let storages = window.iter().flat_map(|w| {
        [w.local_storage(), w.session_storage()]
            .into_iter()
            .filter_map(|s| s.ok().flatten())
    });
    for s in storages {
        let len = s.length().unwrap_or(0);
        let old: Vec<String> = (0..len)
            .filter_map(|i| s.key(i).ok().flatten())
            .filter(|k| k.starts_with("lightexplore."))
            .collect();
        for key in old {
            let new = format!("lightandexplore.{}", &key["lightexplore.".len()..]);
            if let Ok(Some(value)) = s.get_item(&key)
                && s.get_item(&new).ok().flatten().is_none()
            {
                let _ = s.set_item(&new, &value);
            }
            let _ = s.remove_item(&key);
        }
    }
}

fn local() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

fn get(key: &str) -> Option<String> {
    local()?.get_item(key).ok().flatten()
}

fn put(key: &str, value: &str) {
    if let Some(s) = local() {
        let _ = s.set_item(key, value);
    }
}

fn remove(key: &str) {
    if let Some(s) = local() {
        let _ = s.remove_item(key);
    }
}

/// A switch that is on until turned off.
fn on(key: &str) -> bool {
    get(key).is_none_or(|v| v != "off")
}

fn set_on(key: &str, on: bool) {
    put(key, if on { "on" } else { "off" });
}

pub fn sound_on() -> bool {
    on(SOUND)
}

pub fn set_sound_on(on: bool) {
    set_on(SOUND, on);
}

pub fn music_on() -> bool {
    on(MUSIC)
}

pub fn set_music_on(on: bool) {
    set_on(MUSIC, on);
}

/// The controls this browser has used, whose lessons no longer show.
pub fn learned() -> Vec<client::ui::Lesson> {
    let raw = get(LEARNED).unwrap_or_default();
    client::ui::Lesson::ALL
        .into_iter()
        .filter(|l| raw.split(',').any(|n| n == l.name()))
        .collect()
}

pub fn set_learned(learned: &[client::ui::Lesson]) {
    let names: Vec<&str> = learned.iter().map(|l| l.name()).collect();
    put(LEARNED, &names.join(","));
}

pub fn name() -> String {
    get(NAME).unwrap_or_default()
}

pub fn set_name(name: &str) {
    put(NAME, name);
}

/// The class and body a new hero would take, as last picked.
pub fn pick() -> (Class, bool) {
    let raw = get(CLASS).unwrap_or_default();
    let female = raw.ends_with(":f");
    let class = Class::ALL
        .into_iter()
        .find(|c| raw.starts_with(c.name()))
        .unwrap_or(Class::Fighter);
    (class, female)
}

pub fn set_pick(class: Class, female: bool) {
    put(
        CLASS,
        &format!("{}:{}", class.name(), if female { "f" } else { "m" }),
    );
}

fn hero_key(name: &str) -> String {
    format!("lightandexplore.hero.{}", name.trim().to_lowercase())
}

pub fn hero(name: &str) -> Option<CharacterSave> {
    serde_json::from_str(&get(&hero_key(name))?).ok()
}

pub fn set_hero(name: &str, save: &CharacterSave) {
    if let Ok(json) = serde_json::to_string(save) {
        put(&hero_key(name), &json);
    }
}

pub fn forget_hero(name: &str) {
    remove(&hero_key(name));
}

fn world_key(room: &str) -> String {
    format!("lightandexplore.world.{room}")
}

pub fn world(room: &str) -> Option<WorldSave> {
    serde_json::from_str(&get(&world_key(room))?).ok()
}

pub fn set_world(room: &str, w: &WorldSave) {
    if let Ok(json) = serde_json::to_string(w) {
        put(&world_key(room), &json);
    }
}
