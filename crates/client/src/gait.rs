//! Each actor's walk cycle, read off how it actually moves, so its limbs
//! keep pace with its feet.

use std::collections::{BTreeMap, BTreeSet};

use lightrender::figure::{BOW_READY, Character, Hands, Pose, Sling, Stroke, cycles_per_metre, strokes_per_metre};
use game::beast::Species;
use game::item::{Base, Reach};
use game::world::Map;
use game::{ActorId, ActorState, Look, Vec2, flag};

const MAX_GAP_MS: f64 = 100.0;
/// Further than this between frames is a respawn, not a step.
const TELEPORT: f32 = 3.0;
const SMOOTH_MS: f64 = 100.0;
const FALL_MS: f64 = 450.0;
/// How long sliding into the water, or wading out of it, takes to change
/// stride for stroke.
const SWIM_MS: f64 = 350.0;
/// How long a robe opening, or closing on landing, takes to spread the
/// limbs or bring them in.
const GLIDE_MS: f64 = 400.0;
/// How long a blow or a shot's kick lasts.
const SWING_MS: f64 = 320.0;
/// Feet this far over the land is a full leap pose.
const AIR_FULL: f32 = 0.6;

/// The body a figure wears, or `None` for what is drawn in shapes: a
/// turret, and a beast whose body is not loaded or that no figure fits.
pub fn character(look: Look) -> Option<Character> {
    let packed = |c: Character| lightrender::figure::loaded(c).then_some(c);
    Some(match look {
        Look::Beast(Species::GiantSpider | Species::Spiderling | Species::BroodMother) => {
            return packed(Character::Spider);
        }
        Look::Hero { female: true, .. } => Character::Woman,
        Look::Hero { .. } => Character::Man,
        Look::Beast(Species::Wolf | Species::DireWolf | Species::SnowLeopard | Species::GreatLeopard) => Character::Wolf,
        Look::Beast(Species::Fox) => Character::Fox,
        Look::Beast(Species::Stag | Species::Guardian) => Character::Stag,
        Look::Beast(Species::Deer) => Character::Deer,
        // Soldiers of ice and lava are built in a man's shape.
        Look::Beast(Species::IceSoldier | Species::IceKnight | Species::LavaGuardian | Species::LavaTitan) => Character::Man,
        Look::Beast(Species::Crocodile | Species::GreatCroc) | Look::Turret => return None,
    })
}

/// How tall a spider's body was baked.
const SPIDER_TALL: f32 = 1.1;

/// How much bigger than its body was made `look` is drawn.
pub fn scale(look: Look) -> f32 {
    match look {
        Look::Beast(s @ (Species::GiantSpider | Species::Spiderling | Species::BroodMother)) => s.spec().height / SPIDER_TALL,
        Look::Beast(Species::GreatLeopard) => 1.35,
        Look::Beast(Species::IceKnight) => 1.35,
        Look::Beast(Species::LavaGuardian) => 1.25,
        Look::Beast(Species::LavaTitan) => 1.9,
        _ => 1.0,
    }
}

#[derive(Copy, Clone, Debug)]
struct Gait {
    pos: Vec2,
    at_ms: f64,
    rough: f32,
    speed: f32,
    phase: f32,
    clock: f32,
    fall: f32,
    air: f32,
    /// 0 on land, 1 swimming.
    swim: f32,
    /// 0 afoot, 1 flying a robe.
    glide: f32,
    arms: Arms,
}

/// What a figure's body is about, beyond moving.
#[derive(Copy, Clone)]
struct Doing {
    fallen: bool,
    swimming: bool,
    gliding: bool,
}

impl Gait {
    fn at(pos: Vec2, at_ms: f64) -> Gait {
        Gait {
            pos,
            at_ms,
            rough: 0.0,
            speed: 0.0,
            phase: 0.0,
            clock: 0.0,
            fall: 0.0,
            air: 0.0,
            swim: 0.0,
            glide: 0.0,
            arms: Arms::default(),
        }
    }

    /// `character` is `None` for a beast drawn in shapes, which takes a
    /// stride a metre long; `scale` lengthens the stride. A swimmer's
    /// stroke keeps pace with the water as a stride does with the ground.
    fn step(&mut self, character: Option<Character>, scale: f32, pos: Vec2, doing: Doing, now_ms: f64) {
        let Doing { fallen, swimming, gliding } = doing;
        let dt_ms = now_ms - self.at_ms;
        if dt_ms > 0.0 {
            let toward = |v: f32, on: bool, ms: f64| {
                let by = (dt_ms / ms) as f32;
                if on { (v + by).min(1.0) } else { (v - by).max(0.0) }
            };
            self.fall = toward(self.fall, fallen, FALL_MS);
            self.swim = toward(self.swim, swimming, SWIM_MS);
            self.glide = toward(self.glide, gliding, GLIDE_MS);
            self.clock += (dt_ms.min(MAX_GAP_MS) / 1000.0) as f32;
        }
        let moved = pos.distance(self.pos);
        if dt_ms <= 0.0 && moved == 0.0 {
            return;
        }
        if moved > TELEPORT {
            self.rough = 0.0;
            self.speed = 0.0;
        } else if dt_ms > 0.0 && dt_ms <= MAX_GAP_MS {
            let sample = moved / (dt_ms / 1000.0) as f32;
            let k = 1.0 - (-dt_ms / SMOOTH_MS).exp() as f32;
            self.rough += (sample - self.rough) * k;
            self.speed += (self.rough - self.speed) * k;
            let metres = (dt_ms / 1000.0) as f32 * self.speed;
            let per_metre = character.map_or(1.0, |c| match swimming {
                true => strokes_per_metre(c).unwrap_or_else(|| cycles_per_metre(c, self.speed)),
                false => cycles_per_metre(c, self.speed),
            });
            let advance = metres * per_metre / scale.max(0.1);
            self.phase = (self.phase + advance).rem_euclid(1.0);
        }
        self.pos = pos;
        self.at_ms = now_ms;
    }
}

/// How long taking a weapon from the back, or putting it away, takes.
const SHEATHE_MS: f64 = 400.0;
/// A hand weapon comes out with a beast this near: the fight is upon it.
const CLOSE_IN: f32 = 8.0;
/// A swing keeps the weapon out this long with nothing near.
const SWUNG_MS: f64 = 3000.0;
/// The blows a hand weapon deals in turn, each from where the last ended.
const COMBO: [Stroke; 3] = [Stroke::Forehand, Stroke::Backhand, Stroke::Thrust];

/// What a hero's arms are about, kept across frames.
#[derive(Copy, Clone, Debug)]
struct Arms {
    weapon: Option<Base>,
    /// 0 slung, 1 in hand; in between, being taken out or put away.
    drawn: f32,
    /// When it last struck or shot.
    swung_ms: f64,
    /// When the weapon last came fully to hand.
    ready_ms: f64,
    stroke: Stroke,
    strokes: usize,
}

impl Default for Arms {
    fn default() -> Arms {
        Arms {
            weapon: None,
            drawn: 0.0,
            swung_ms: f64::NEG_INFINITY,
            ready_ms: f64::NEG_INFINITY,
            stroke: Stroke::Forehand,
            strokes: 0,
        }
    }
}

/// How far off a beast must be for a hero holding `weapon` not to take it
/// out: a bow's whole range, a sword's few strides.
fn reach(weapon: Base) -> f32 {
    match weapon.attack().kind {
        Reach::Shot { range, .. } => range,
        Reach::Melee { .. } => CLOSE_IN,
    }
}

impl Arms {
    fn update(&mut self, weapon: Option<Base>, flags: u16, near: impl FnOnce(f32) -> bool, dt_ms: f64, now_ms: f64) {
        self.weapon = weapon;
        let Some(w) = weapon else {
            self.drawn = 0.0;
            return;
        };
        let was = self.drawn;
        if flags & flag::SWING != 0 && now_ms - self.swung_ms > SWING_MS {
            self.swung_ms = now_ms;
            // Out of nowhere, a blow comes with the weapon already in hand.
            self.drawn = 1.0;
            self.stroke = if flags & flag::BEHIND != 0 {
                Stroke::Behind
            } else {
                COMBO[self.strokes % COMBO.len()]
            };
            self.strokes += 1;
        }
        let engaged = now_ms - self.swung_ms < SWUNG_MS || near(reach(w));
        let by = (dt_ms / SHEATHE_MS) as f32;
        self.drawn = if engaged { (self.drawn + by).min(1.0) } else { (self.drawn - by).max(0.0) };
        if self.drawn == 1.0 && was < 1.0 {
            self.ready_ms = now_ms;
        }
    }

    fn hands(&self, now_ms: f64) -> (Hands, Arrow) {
        let Some(w) = self.weapon.filter(|_| self.drawn > 0.0) else {
            return (Hands::Free, Arrow::None);
        };
        if self.drawn < 1.0 {
            let t = 1.0 - (2.0 * self.drawn - 1.0).abs();
            return (Hands::Sheath { at: sling(w), t }, Arrow::None);
        }
        let since = now_ms - self.swung_ms;
        match w {
            Base::Bow if self.swung_ms >= self.ready_ms => shooting(since, false),
            Base::Bow => shooting(now_ms - self.ready_ms + RELEASE_MS, true),
            _ if !w.ranged() && since < SWING_MS => (
                Hands::Stroke {
                    kind: self.stroke,
                    t: (since / SWING_MS) as f32,
                },
                Arrow::None,
            ),
            _ => (Hands::Free, Arrow::None),
        }
    }
}

/// Where an arrow is while a bow is shot.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Arrow {
    None,
    /// In the string hand, `t` 0 just out of the quiver, 1 at the bow.
    Fetched(f32),
    /// On the string.
    Nocked,
}

/// The string snaps forward and the hand comes off it.
const RELEASE_MS: f64 = 100.0;
/// Back to the quiver and an arrow to the bow.
const FETCH_MS: f64 = 300.0;
/// The arrow set on the string.
const NOCK_MS: f64 = 150.0;
/// Bow up and string to the cheek, done just as a bow's next shot comes.
const PULL_MS: f64 = 250.0;
/// No shot for this long after the last, an archer eases to a ready.
const EASE_MS: f64 = 1500.0;
/// The ready an archer eases to: bow low, the arrow on a slack string.
const RELAXED: (f32, f32) = (BOW_READY, 0.1);

/// The bow arm, string hand and arrow `since_ms` after an arrow left the
/// bow. The `first` arrow of a fight is fetched with the bow still low.
pub fn shooting(since_ms: f64, first: bool) -> (Hands, Arrow) {
    let smooth = |x: f64| {
        let x = x.clamp(0.0, 1.0) as f32;
        x * x * (3.0 - 2.0 * x)
    };
    let hands = |raise: f32, pull: f32, fetch: f32| Hands::Bow { raise, pull, fetch };
    let nocked = RELEASE_MS + FETCH_MS;
    let drawn = nocked + NOCK_MS + PULL_MS;
    if since_ms < RELEASE_MS {
        return (hands(1.0, 1.0, 0.0), Arrow::None);
    }
    if since_ms < nocked {
        let u = (since_ms - RELEASE_MS) / FETCH_MS;
        let from = if first { 0.0 } else { 1.0 };
        let eased = smooth(u);
        let fetch = (std::f32::consts::PI * eased).sin();
        let arrow = if u < 0.5 { Arrow::None } else { Arrow::Fetched((2.0 * u - 1.0) as f32) };
        return (hands(from + (BOW_READY - from) * eased, from * (1.0 - eased), fetch), arrow);
    }
    let pulled = smooth((since_ms - nocked - NOCK_MS) / PULL_MS);
    let eased = smooth((since_ms - EASE_MS.max(drawn)) / PULL_MS);
    let raise = BOW_READY + (1.0 - BOW_READY) * pulled;
    let mix = |from: f32, to: f32| from * (1.0 - eased) + to * eased;
    let (raise, pull) = (mix(raise, RELAXED.0), mix(pulled, RELAXED.1));
    (hands(raise, pull, 0.0), Arrow::Nocked)
}

/// Where `weapon` is carried when it is not in hand.
pub fn sling(weapon: Base) -> Sling {
    match weapon {
        Base::Bow => Sling::LeftShoulder,
        Base::Wrench | Base::ArcGun => Sling::Hip,
        _ => Sling::RightShoulder,
    }
}

/// What a hero's hands hold, beyond how its arms are posed.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Hold {
    /// The weapon is in hand, not slung.
    pub drawn: bool,
    pub arrow: Arrow,
    /// How far through a shot or blow, 0 to 1, or `None` between them.
    pub swing: Option<f32>,
}

impl Hold {
    /// Weapon in hand, nothing else happening.
    pub const READY: Hold = Hold {
        drawn: true,
        arrow: Arrow::None,
        swing: None,
    };
}

/// Walk cycles of every actor in view, kept across frames.
#[derive(Clone, Debug, Default)]
pub struct Gaits {
    walks: BTreeMap<ActorId, Gait>,
    at_ms: f64,
}

impl Gaits {
    pub fn update<'a>(&mut self, actors: impl Iterator<Item = &'a ActorState>, map: &Map, now_ms: f64) {
        let dt_ms = (now_ms - self.at_ms).clamp(0.0, MAX_GAP_MS);
        self.at_ms = now_ms;
        let actors: Vec<&ActorState> = actors.collect();
        let beasts: Vec<Vec2> = actors.iter().filter(|a| a.is_beast() && !a.downed()).map(|a| a.body.pos).collect();
        let mut seen = BTreeSet::new();
        for a in actors {
            let ch = character(a.look);
            if ch.is_none() && !a.is_beast() {
                continue;
            }
            seen.insert(a.id);
            let fallen = a.downed();
            let g = self.walks.entry(a.id).or_insert_with(|| Gait {
                fall: f32::from(u8::from(fallen)),
                ..Gait::at(a.body.pos, now_ms)
            });
            let swimming = game::physics::swimming(map, a.body);
            let doing = Doing {
                fallen,
                swimming,
                gliding: a.body.gliding,
            };
            g.step(ch, scale(a.look), a.body.pos, doing, now_ms);
            // Afloat, the water bears it up as the land would.
            let land = map.height(a.body.pos).unwrap_or(a.body.z);
            let land = game::physics::float_at(map, a.body.pos).map_or(land, |f| f.max(land));
            g.air = ((a.body.z - land) / AIR_FULL).clamp(0.0, 1.0);
            let weapon = match a.look {
                Look::Hero { weapon, .. } => weapon.map(|(b, _)| b),
                _ => None,
            };
            let near = |reach: f32| beasts.iter().any(|b| b.distance(a.body.pos) <= reach);
            g.arms.update(weapon, a.flags, near, dt_ms, now_ms);
        }
        self.walks.retain(|id, _| seen.contains(id));
    }

    pub fn pose(&self, id: ActorId) -> Pose {
        self.walks.get(&id).map_or_else(Pose::default, |g| Pose {
            phase: g.phase,
            speed: g.speed,
            air: g.air,
            clock: g.clock,
            hands: g.arms.hands(self.at_ms).0,
            fallen: g.fall * g.fall,
            swim: g.swim,
            glide: g.glide,
            act: None,
        })
    }

    /// What `id` holds and how.
    pub fn hold(&self, id: ActorId) -> Hold {
        let Some(g) = self.walks.get(&id) else {
            return Hold::READY;
        };
        let t = (self.at_ms - g.arms.swung_ms) / SWING_MS;
        Hold {
            drawn: g.arms.drawn >= 0.5,
            arrow: g.arms.hands(self.at_ms).1,
            swing: (0.0..1.0).contains(&t).then_some(t as f32),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game::stats::Class;
    use game::{Body, item::Grade};

    fn actor(id: u32, look: Look, pos: Vec2) -> ActorState {
        ActorState {
            id: ActorId(id),
            look,
            body: Body { pos, ..Body::default() },
            hp: 100,
            level: 1,
            flags: 0,
            name: 0,
        }
    }

    fn hero(weapon: Base) -> ActorState {
        let look = Look::Hero {
            class: Class::Fighter,
            female: false,
            weapon: Some((weapon, Grade::Mundane)),
            shield: false,
            weapon_glow: 0,
            wheels: false,
        };
        actor(1, look, Vec2::ZERO)
    }

    /// Whether a hero holding `weapon` has it in hand after a second with
    /// a wolf `away` metres off, if there is one.
    fn in_hand(weapon: Base, away: Option<f32>) -> bool {
        let map = Map::new(1);
        let wolf = away.map(|d| actor(2, Look::Beast(Species::Wolf), Vec2::new(0.0, d)));
        let mut gaits = Gaits::default();
        for frame in 0..60 {
            let all = std::iter::once(hero(weapon)).chain(wolf);
            let all: Vec<ActorState> = all.collect();
            gaits.update(all.iter(), &map, f64::from(frame) * 16.0);
        }
        gaits.hold(ActorId(1)).drawn
    }

    /// Afloat over a deep river a hero swims, not leaps, and slides back
    /// to its stride once ashore.
    #[test]
    fn a_hero_afloat_swims_rather_than_leaps() {
        art::installed();
        let mut map = Map::new(7);
        let river = *map.route.rivers.values().next().expect("a river");
        let town = map.route.towns[0];
        for k in game::world::ChunkKey::of(river.center)
            .around(1)
            .into_iter()
            .chain(game::world::ChunkKey::of(town).around(1))
        {
            map.ensure(k);
        }
        let float = game::physics::float_at(&map, river.center).expect("deep enough to swim");
        let mut a = actor(
            1,
            Look::Hero {
                class: Class::Fighter,
                female: false,
                weapon: None,
                shield: false,
                weapon_glow: 0,
                wheels: false,
            },
            river.center,
        );
        a.body.z = float;
        let mut gaits = Gaits::default();
        let mut t = 0.0;
        let mut run = |a: &ActorState, gaits: &mut Gaits| {
            for _ in 0..40 {
                t += 16.0;
                gaits.update(std::iter::once(a), &map, t);
            }
            gaits.pose(a.id)
        };
        let swimming = run(&a, &mut gaits);
        assert_eq!((swimming.swim, swimming.air), (1.0, 0.0), "{swimming:?}");
        a.body.pos = town;
        a.body.z = map.height(town).expect("built");
        let ashore = run(&a, &mut gaits);
        assert_eq!(ashore.swim, 0.0, "{ashore:?}");
    }

    #[test]
    fn a_weapon_stays_slung_until_a_beast_comes_within_its_reach() {
        art::installed();
        assert!(!in_hand(Base::Sword, None), "nothing near");
        assert!(in_hand(Base::Sword, Some(5.0)), "a wolf at hand");
        assert!(!in_hand(Base::Sword, Some(20.0)), "a wolf far off");
        assert!(in_hand(Base::Bow, Some(20.0)), "a wolf in bowshot");
        assert!(!in_hand(Base::Bow, Some(40.0)), "a wolf past bowshot");
        assert!(reach(Base::Bow) > reach(Base::Sword) && reach(Base::Sword) > 2.5);
    }

    #[test]
    fn taking_a_weapon_out_reaches_for_it_and_never_jumps() {
        let mut arms = Arms {
            weapon: Some(Base::Sword),
            ..Arms::default()
        };
        let mut last = Hands::Free;
        for frame in 0..40 {
            arms.update(Some(Base::Sword), 0, |_| true, 16.0, f64::from(frame) * 16.0);
            let (hands, _) = arms.hands(f64::from(frame) * 16.0);
            if let (Hands::Sheath { t: a, .. }, Hands::Sheath { t: b, .. }) = (last, hands) {
                assert!((a - b).abs() < 0.1, "{a} to {b}");
            }
            last = hands;
        }
        assert_eq!(last, Hands::Free, "in hand and at rest");
    }

    #[test]
    fn blows_take_turns_and_one_behind_cuts_back() {
        let mut arms = Arms::default();
        let mut kinds = Vec::new();
        for (i, flags) in [flag::SWING, flag::SWING, flag::SWING, flag::SWING | flag::BEHIND].into_iter().enumerate() {
            let now = i as f64 * 600.0;
            arms.update(Some(Base::Sword), flags, |_| true, 16.0, now);
            match arms.hands(now + 100.0).0 {
                Hands::Stroke { kind, .. } => kinds.push(kind),
                other => panic!("swinging, {other:?}"),
            }
        }
        assert_eq!(kinds[3], Stroke::Behind);
        assert!(kinds[0] != kinds[1] && kinds[1] != kinds[2] && kinds[0] != kinds[2], "{kinds:?}");
    }

    #[test]
    fn an_archer_fetches_nocks_and_draws_in_time_for_the_next_shot() {
        let every = f64::from(Base::Bow.attack().every) * 1000.0;
        assert_eq!(shooting(RELEASE_MS / 2.0, false).1, Arrow::None, "just loosed");
        assert!(matches!(shooting(RELEASE_MS + FETCH_MS * 0.75, false).1, Arrow::Fetched(_)));
        let Hands::Bow { fetch, .. } = shooting(RELEASE_MS + FETCH_MS / 2.0, false).0 else {
            panic!()
        };
        assert!(fetch > 0.99, "at the quiver, {fetch}");
        assert_eq!(shooting(RELEASE_MS + FETCH_MS + 10.0, false).1, Arrow::Nocked);
        let (Hands::Bow { raise, pull, .. }, Arrow::Nocked) = shooting(every - 10.0, false) else {
            panic!()
        };
        assert!(raise > 0.99 && pull > 0.99, "at full draw for the next shot, {raise} {pull}");
        let Hands::Bow { raise, pull, .. } = shooting(5000.0, false).0 else {
            panic!()
        };
        assert_eq!((raise, pull), RELAXED, "eased to a ready");
        let mut last = shooting(RELEASE_MS, true).0;
        assert_eq!(
            last,
            Hands::Bow {
                raise: 0.0,
                pull: 0.0,
                fetch: 0.0
            },
            "the first arrow starts from a carried bow"
        );
        for ms in (RELEASE_MS as u32..3000).step_by(16) {
            let (
                Hands::Bow {
                    raise: r0,
                    pull: p0,
                    fetch: f0,
                },
                (Hands::Bow { raise, pull, fetch }, _),
            ) = (last, shooting(f64::from(ms), true))
            else {
                panic!()
            };
            assert!(
                (raise - r0).abs() < 0.15 && (pull - p0).abs() < 0.15 && (fetch - f0).abs() < 0.2,
                "a jump at {ms}"
            );
            last = Hands::Bow { raise, pull, fetch };
        }
    }
}
