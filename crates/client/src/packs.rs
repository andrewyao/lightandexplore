//! Which bodies to have loaded: each leg's creatures come in a pack of
//! their own, fetched as the leg comes near and dropped once it has been
//! left behind a while, so only what is close takes memory.

use std::collections::{BTreeMap, BTreeSet};

use engine::figure::Character;
use game::Vec2;
use game::world::{Route, TOWN_RADIUS, Theme};

/// Within this of a town, the leg beyond it is fetched ahead.
pub const PREFETCH: f32 = 150.0;
/// A pack no longer wanted is kept this long, so walking back and forth
/// over a leg's edge does not fetch it again and again.
pub const LINGER_MS: f64 = 30_000.0;
/// A fetch that failed is tried again after this long.
pub const RETRY_MS: f64 = 10_000.0;

/// The pack `theme`'s creatures come in, by its file's name, if any: the
/// rest are built in.
pub fn pack(theme: Theme) -> Option<&'static str> {
    match theme {
        Theme::SpiderCave => Some("spider-cave"),
        _ => None,
    }
}

/// Where the pack named `name` is served from.
pub fn url(name: &str) -> String {
    format!("assets/packs/{name}.bin")
}

/// The legs worth having loaded at `p`: the one it is on, and near a town
/// the legs either side of it.
pub fn wanted(route: &Route, p: Vec2) -> BTreeSet<Theme> {
    let mut out = BTreeSet::from([route.theme_at(p)]);
    let (n, d) = route.nearest_town(p);
    if d <= PREFETCH + TOWN_RADIUS {
        out.extend(route.legs.get(n).copied());
        out.extend(route.legs.get(n + 1).copied());
    }
    out
}

/// What to do about a pack.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    /// Fetch it from `url`.
    Fetch { theme: Theme, url: String },
    /// Free these bodies.
    Drop(Vec<Character>),
}

#[derive(Clone, Debug, PartialEq)]
enum State {
    Fetching,
    Loaded {
        bodies: Vec<Character>,
        /// Since when it has not been wanted.
        idle_since: Option<f64>,
    },
    Failed {
        until: f64,
    },
}

/// Every pack fetched, loaded, or failed.
#[derive(Clone, Debug, Default)]
pub struct Packs {
    packs: BTreeMap<Theme, State>,
}

impl Packs {
    /// What to fetch and what to drop at `now_ms`, `wanted` being the legs
    /// to have.
    pub fn update(&mut self, wanted: &BTreeSet<Theme>, now_ms: f64) -> Vec<Order> {
        let mut orders = Vec::new();
        for &theme in wanted {
            let Some(name) = pack(theme) else { continue };
            match self.packs.get_mut(&theme) {
                None => {}
                Some(State::Failed { until }) if *until <= now_ms => {}
                Some(State::Loaded { idle_since, .. }) => {
                    *idle_since = None;
                    continue;
                }
                Some(_) => continue,
            }
            self.packs.insert(theme, State::Fetching);
            orders.push(Order::Fetch { theme, url: url(name) });
        }
        let mut gone = Vec::new();
        for (theme, state) in &mut self.packs {
            if wanted.contains(theme) {
                continue;
            }
            if let State::Loaded { bodies, idle_since } = state {
                let since = *idle_since.get_or_insert(now_ms);
                if now_ms - since >= LINGER_MS {
                    orders.push(Order::Drop(bodies.clone()));
                    gone.push(*theme);
                }
            }
        }
        for theme in gone {
            self.packs.remove(&theme);
        }
        orders
    }

    /// A fetch came back: with the bodies it loaded, or failed.
    pub fn arrived(&mut self, theme: Theme, bodies: Option<Vec<Character>>, now_ms: f64) {
        let state = match bodies {
            Some(bodies) => State::Loaded { bodies, idle_since: None },
            None => State::Failed { until: now_ms + RETRY_MS },
        };
        self.packs.insert(theme, state);
    }

    /// The packs loaded now.
    pub fn loaded(&self) -> BTreeSet<Theme> {
        self.packs
            .iter()
            .filter(|(_, s)| matches!(s, State::Loaded { .. }))
            .map(|(t, _)| *t)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spider() -> BTreeSet<Theme> {
        BTreeSet::from([Theme::SpiderCave, Theme::Grassland])
    }

    #[test]
    fn a_pack_is_fetched_once_kept_while_wanted_and_dropped_after_lingering() {
        let mut packs = Packs::default();
        let orders = packs.update(&spider(), 0.0);
        assert_eq!(
            orders,
            vec![Order::Fetch {
                theme: Theme::SpiderCave,
                url: "assets/packs/spider-cave.bin".into()
            }],
            "only a leg with a pack fetches one"
        );
        assert!(packs.update(&spider(), 100.0).is_empty(), "not twice while in flight");
        packs.arrived(Theme::SpiderCave, Some(vec![Character::Spider]), 200.0);
        assert_eq!(packs.loaded(), BTreeSet::from([Theme::SpiderCave]));

        let elsewhere = BTreeSet::from([Theme::Grassland]);
        assert!(packs.update(&elsewhere, 1_000.0).is_empty(), "kept a while after leaving");
        // Back before it lingered out: the clock starts over.
        assert!(packs.update(&spider(), 1_000.0 + LINGER_MS - 1.0).is_empty());
        assert!(packs.update(&elsewhere, 50_000.0).is_empty());
        assert!(packs.update(&elsewhere, 50_000.0 + LINGER_MS - 1.0).is_empty());
        assert_eq!(packs.update(&elsewhere, 50_000.0 + LINGER_MS), vec![Order::Drop(vec![Character::Spider])]);
        assert!(packs.loaded().is_empty());
        assert_eq!(packs.update(&spider(), 90_000.0).len(), 1, "fetched again on return");
    }

    #[test]
    fn a_failed_fetch_is_tried_again_later() {
        let mut packs = Packs::default();
        packs.update(&spider(), 0.0);
        packs.arrived(Theme::SpiderCave, None, 10.0);
        assert!(packs.update(&spider(), 10.0 + RETRY_MS - 1.0).is_empty());
        assert_eq!(packs.update(&spider(), 10.0 + RETRY_MS).len(), 1);
    }

    #[test]
    fn the_next_leg_is_wanted_from_near_its_town() {
        let (route, n) = (0..)
            .find_map(|seed| {
                let r = Route::new(seed);
                let n = r.legs.iter().skip(2).position(|t| *t == Theme::SpiderCave)? + 2;
                (r.legs[n - 1] != Theme::SpiderCave).then_some((r, n))
            })
            .expect("a world with a spider cave");
        // Walking the leg before it, toward its first town.
        let before = route.path[4 * (n - 2) + 1];
        assert!(!wanted(&route, before).contains(&Theme::SpiderCave), "too far to fetch");
        let near = route.path[4 * (n - 2) + 3];
        assert!(route.nearest_town(near).1 < PREFETCH);
        assert!(wanted(&route, near).contains(&Theme::SpiderCave), "fetched ahead");
        assert!(wanted(&route, route.path[4 * (n - 1) + 2]).contains(&Theme::SpiderCave));
    }
}
