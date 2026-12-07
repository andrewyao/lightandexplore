//! What this browser keeps between visits, in `localStorage`: your name,
//! your heroes by name, and each room's world.

use game::save::{CharacterSave, WorldSave};
use game::stats::Class;

const NAME: &str = "lightexplore.name";
const CLASS: &str = "lightexplore.class";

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
    put(CLASS, &format!("{}:{}", class.name(), if female { "f" } else { "m" }));
}

fn hero_key(name: &str) -> String {
    format!("lightexplore.hero.{}", name.trim().to_lowercase())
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
    format!("lightexplore.world.{room}")
}

pub fn world(room: &str) -> Option<WorldSave> {
    serde_json::from_str(&get(&world_key(room))?).ok()
}

pub fn set_world(room: &str, w: &WorldSave) {
    if let Ok(json) = serde_json::to_string(w) {
        put(&world_key(room), &json);
    }
}
