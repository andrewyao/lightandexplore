//! One fixed step of walking, shared by the room, its bots and beasts, and
//! the client's prediction.

use crate::geom::{Footprint, Vec2, facing, right};
use crate::model::{Body, Input, TICK_HZ};
use crate::world::Map;

/// A hero's radius on the ground.
pub const BODY_RADIUS: f32 = 0.4;

/// Metres per second per second.
pub const GRAVITY: f32 = 20.0;
/// Leaving the ground at this rises about 1.2 m.
pub const JUMP_SPEED: f32 = 7.0;
/// A leap draught's jump, as a multiple of `JUMP_SPEED`.
pub const LEAP: f32 = 1.8;
/// Rise per metre walked; steeper uphill is a climb.
pub const WALK_SLOPE: f32 = 1.0;
/// Climbing speed as a share of walking speed, bare-handed and with picks.
pub const CLIMB: f32 = 0.25;
pub const CLIMB_PICKS: f32 = 0.6;
/// Ground dropping more than this in one step leaves you in the air.
pub const STEP_DOWN: f32 = 0.5;
/// A fall from higher than this hurts.
pub const SAFE_FALL: f32 = 4.0;
/// Share of full health lost per metre fallen past `SAFE_FALL`.
pub const FALL_HURT: f32 = 0.12;

const DT: f32 = 1.0 / TICK_HZ as f32;
const ON_GROUND: f32 = 1e-3;

/// How something gets about.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Gait {
    Walk,
    /// Hovers `cruise` metres over the ground and never falls.
    Fly { cruise: f32 },
}

/// How fast a body moves, jumps, and climbs.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Motion {
    /// Metres per second on the flat.
    pub speed: f32,
    /// Multiplies `JUMP_SPEED`.
    pub jump: f32,
    /// Share of `speed` kept on a climb.
    pub climb: f32,
    pub gait: Gait,
}

impl Motion {
    pub fn walk(speed: f32) -> Motion {
        Motion {
            speed,
            jump: 1.0,
            climb: CLIMB,
            gait: Gait::Walk,
        }
    }

    /// A hero's, the room's and the replica's alike.
    pub fn hero(speed: f32, leaping: bool, picks: bool) -> Motion {
        Motion {
            jump: if leaping { LEAP } else { 1.0 },
            climb: if picks { CLIMB_PICKS } else { CLIMB },
            ..Motion::walk(speed)
        }
    }
}

/// How far a fall that lands at `vz` dropped.
fn fallen(vz: f32) -> f32 {
    if vz < 0.0 { vz * vz / (2.0 * GRAVITY) } else { 0.0 }
}

/// Eases a flyer toward `cruise` over the ground `g`, never under it.
fn hover(z: f32, g: f32, cruise: f32) -> f32 {
    (z + (g + cruise - z) * (3.0 * DT)).max(g)
}

/// Moves `body` one tick by `input`, sliding along whatever blocks it,
/// climbing what is too steep to walk, and falling off what drops away.
/// Returns the height fallen if it landed this tick.
///
/// Ground not yet loaded counts as level with the feet, so nothing falls
/// into the unknown.
pub fn step(body: Body, input: &Input, m: Motion, map: &Map) -> (Body, Option<f32>) {
    let ground = |p: Vec2, z: f32| map.height(p).unwrap_or(z);
    let dir = facing(input.yaw) * input.mv.x + right(input.yaw) * input.mv.y;
    let want = dir * (m.speed * DT);
    let mut pos = slide(body.pos, body.pos + want, BODY_RADIUS, map);
    let yaw = input.yaw;
    let (mut z, mut vz) = (body.z, body.vz);
    if let Gait::Fly { cruise } = m.gait {
        let z = hover(z, ground(pos, z), cruise);
        return (Body { pos, yaw, z, vz: 0.0 }, None);
    }
    let here = ground(body.pos, z);
    if vz <= 0.0 && z <= here + ON_GROUND {
        z = z.max(here);
        let run = pos.distance(body.pos);
        let rise = ground(pos, z) - z;
        if rise > WALK_SLOPE * run && run > 0.0 {
            let k = m.climb * run / run.hypot(rise);
            pos = slide(body.pos, body.pos + want * k, BODY_RADIUS, map);
        }
        let g = ground(pos, z);
        if input.jump {
            vz = JUMP_SPEED * m.jump;
        } else if g >= z - STEP_DOWN {
            return (Body { pos, yaw, z: g, vz: 0.0 }, None);
        }
    }
    vz -= GRAVITY * DT;
    z += vz * DT;
    let mut g = ground(pos, z);
    if g > z + STEP_DOWN {
        // Terrain is a wall to anything in the air below its top.
        pos = body.pos;
        g = ground(pos, z);
    }
    if z <= g {
        return (Body { pos, yaw, z: g, vz: 0.0 }, Some(fallen(vz)));
    }
    (Body { pos, yaw, z, vz }, None)
}

/// Moves a beast of `radius` toward `to`. A walker turns back from any rise
/// a hero would have to climb and otherwise keeps to the ground, however
/// far it drops.
pub fn prowl(body: Body, to: Vec2, radius: f32, gait: Gait, map: &Map) -> Body {
    let pos = slide(body.pos, to, radius, map);
    let g = map.height(pos).unwrap_or(body.z);
    match gait {
        Gait::Walk => {
            let here = map.height(body.pos).unwrap_or(body.z);
            if g - here > WALK_SLOPE * pos.distance(body.pos) {
                return body;
            }
            Body { pos, z: g, vz: 0.0, ..body }
        }
        Gait::Fly { cruise } => Body {
            pos,
            z: hover(body.z, g, cruise),
            vz: 0.0,
            ..body
        },
    }
}

/// Where a body of `radius` moving from `from` toward `to` ends up, pushed
/// clear of every solid.
pub fn slide(from: Vec2, to: Vec2, radius: f32, map: &Map) -> Vec2 {
    let mut solids: Vec<Footprint> = Vec::new();
    let reach = from.distance(to) + radius + 0.5;
    map.solids_near(from, reach, &mut solids);
    let mut p = to;
    for _ in 0..3 {
        let mut moved = false;
        for s in &solids {
            let q = s.clear(p, radius);
            if q != p {
                p = q;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    p
}

/// Whether a straight line from `a` to `b` is free of solids.
pub fn clear_line(a: Vec2, b: Vec2, map: &Map) -> bool {
    let mut solids = Vec::new();
    let mid = a.lerp(b, 0.5);
    map.solids_near(mid, a.distance(b) / 2.0 + 0.5, &mut solids);
    let d = b - a;
    solids.iter().all(|s| match s.line_span(a, d) {
        Some((enter, exit)) => exit <= 0.0 || enter >= 1.0,
        None => true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::facing;
    use crate::model::Tick;
    use crate::world::{Biome, Chunk, ChunkKey, HEIGHT_SIDE, HEIGHT_STEP, PropKind};
    use std::f32::consts::FRAC_PI_2;

    fn walk(yaw: f32) -> Input {
        Input {
            tick: Tick(1),
            mv: Vec2::new(1.0, 0.0),
            yaw,
            ..Input::default()
        }
    }

    fn walked(b: Body, input: &Input, map: &Map) -> Body {
        step(b, input, Motion::walk(5.0), map).0
    }

    #[test]
    fn open_ground_walks_at_speed() {
        let map = Map::new(1);
        let b = walked(Body::default(), &walk(0.0), &map);
        assert!((b.pos.y - 0.25).abs() < 1e-5);
    }

    #[test]
    fn walking_never_ends_inside_a_solid() {
        let mut map = Map::new(9);
        for k in ChunkKey::new(0, 0).around(2) {
            map.ensure(k);
        }
        let trees: Vec<Vec2> = map
            .chunks()
            .flat_map(|c| c.props.iter())
            .filter(|p| matches!(p.kind, PropKind::Tree(_) | PropKind::Pine(_) | PropKind::Post))
            .map(|p| p.pos)
            .take(20)
            .collect();
        assert!(!trees.is_empty());
        for t in trees {
            let mut b = Body {
                pos: t + Vec2::new(-3.0, -3.0),
                ..Body::default()
            };
            let yaw = crate::geom::yaw_toward(t - b.pos);
            for _ in 0..60 {
                b = walked(b, &walk(yaw), &map);
            }
            let mut solids = Vec::new();
            map.solids_near(b.pos, 1.0, &mut solids);
            for s in solids {
                assert!(s.distance(b.pos) >= BODY_RADIUS - 1e-3, "{s:?} {b:?}");
            }
        }
    }

    /// Walking along town 1's palisade, leaning into it, at `angle` round
    /// the town: how far the hero gets in two seconds.
    fn along_the_wall(map: &Map, angle: f32, lean: f32) -> f32 {
        let c = map.route.towns[0];
        let radius = crate::world::TOWN_RADIUS;
        let mut b = Body {
            pos: c + facing(angle) * (radius - 0.6),
            ..Body::default()
        };
        // Push straight into the wall first, as a player walking at it does.
        for _ in 0..10 {
            let out = crate::geom::yaw_toward(b.pos - c);
            b = walked(b, &walk(out), map);
        }
        let start = b.pos;
        for _ in 0..40 {
            let out = crate::geom::yaw_toward(b.pos - c);
            // A quarter turn round the town, tipped `lean` outward.
            let yaw = out + std::f32::consts::FRAC_PI_2 - lean;
            b = walked(b, &walk(yaw), map);
        }
        b.pos.distance(start)
    }

    #[test]
    fn a_hero_leaning_on_the_palisade_slides_along_it() {
        let mut map = Map::new(9);
        for k in ChunkKey::of(map.route.towns[0]).around(2) {
            map.ensure(k);
        }
        let (into, out) = map.route.openings(0);
        let gaps: Vec<Vec2> = into.into_iter().chain(out).collect();
        let mut tried = 0;
        for i in 0..24 {
            let angle = i as f32 / 24.0 * std::f32::consts::TAU;
            // Start well clear of the openings, on solid wall.
            if gaps.iter().any(|g| g.normalize_or_zero().dot(facing(angle)) > 0.82) {
                continue;
            }
            tried += 1;
            for lean in [0.0, 0.3, 0.7, 1.1] {
                let got = along_the_wall(&map, angle, lean);
                assert!(got > 4.0, "stuck at angle {angle} leaning {lean}: moved {got}");
            }
        }
        assert!(tried > 10);
    }

    /// One chunk at the origin whose ground at each `x` is `rise(x)`.
    fn land(rise: impl Fn(f32) -> f32) -> Map {
        let mut map = Map::new(1);
        let heights = (0..HEIGHT_SIDE * HEIGHT_SIDE)
            .map(|i| rise((i % HEIGHT_SIDE) as f32 * HEIGHT_STEP))
            .collect();
        map.insert(Chunk {
            key: ChunkKey::new(0, 0),
            biome: Biome::Hills,
            props: Vec::new(),
            roads: Vec::new(),
            sites: Vec::new(),
            spawns: Vec::new(),
            heights,
        });
        map
    }

    fn standing(map: &Map, x: f32) -> Body {
        let pos = Vec2::new(x, 16.0);
        Body {
            pos,
            z: map.height(pos).expect("loaded"),
            ..Body::default()
        }
    }

    /// Toward +x, `jump` on every tick.
    fn east(mv: f32, jump: bool) -> Input {
        Input {
            mv: Vec2::new(mv, 0.0),
            yaw: FRAC_PI_2,
            jump,
            ..Input::default()
        }
    }

    /// Steps until it lands or `ticks` run out: the body, the highest its
    /// feet got, and the fall it landed from.
    fn until_landed(mut b: Body, input: &Input, m: Motion, map: &Map, ticks: u32) -> (Body, f32, Option<f32>) {
        let mut top = b.z;
        for _ in 0..ticks {
            let (next, landed) = step(b, input, m, map);
            b = next;
            top = top.max(b.z);
            if landed.is_some() {
                return (b, top, landed);
            }
        }
        (b, top, None)
    }

    #[test]
    fn a_jump_rises_about_a_metre_and_lands_where_it_left() {
        let map = land(|_| 3.0);
        let start = standing(&map, 16.0);
        let (end, top, fell) = until_landed(start, &east(0.0, true), Motion::walk(5.0), &map, 60);
        assert!((1.0..1.5).contains(&(top - 3.0)), "peak {top}");
        assert_eq!(end.pos, start.pos);
        assert_eq!((end.z, end.vz), (3.0, 0.0));
        assert!(fell.is_some_and(|f| f < SAFE_FALL), "{fell:?}");
    }

    #[test]
    fn a_leap_jumps_about_three_times_as_high() {
        let map = land(|_| 0.0);
        let leap = Motion::hero(5.0, true, false);
        let (_, top, _) = until_landed(standing(&map, 16.0), &east(0.0, true), leap, &map, 80);
        assert!((3.4..4.4).contains(&top), "peak {top}");
    }

    /// Walks east off a ledge `drop` metres high: how far it fell, 0 if it
    /// could walk down.
    fn off_a_ledge(drop: f32) -> f32 {
        let map = land(|x| if x <= 16.0 { drop } else { 0.0 });
        let (end, _, fell) = until_landed(standing(&map, 14.0), &east(1.0, false), Motion::walk(5.0), &map, 30);
        assert_eq!(end.z, 0.0, "at the foot");
        fell.unwrap_or(0.0)
    }

    #[test]
    fn walking_off_a_ledge_falls_its_height() {
        assert!(off_a_ledge(3.0) < SAFE_FALL);
        let ten = off_a_ledge(10.0);
        assert!((8.5..10.5).contains(&ten), "{ten}");
    }

    #[test]
    fn walking_down_a_gentle_slope_keeps_the_feet_on_it() {
        let map = land(|x| 20.0 - 0.8 * x);
        let mut b = standing(&map, 4.0);
        for _ in 0..80 {
            let (next, landed) = step(b, &east(1.0, false), Motion::walk(5.0), &map);
            assert_eq!(landed, None);
            assert_eq!(next.z, map.height(next.pos).expect("loaded"));
            b = next;
        }
    }

    /// How far east 20 ticks get from the foot of ground rising 2 m per
    /// metre, and how high.
    fn up_the_rock(climb: f32) -> (f32, f32) {
        let map = land(|x| (2.0 * (x - 8.0)).max(0.0));
        let m = Motion { climb, ..Motion::walk(5.0) };
        let mut b = standing(&map, 8.0);
        for _ in 0..20 {
            b = step(b, &east(1.0, false), m, &map).0;
        }
        assert_eq!(b.z, map.height(b.pos).expect("loaded"), "on the rock face");
        (b.pos.x - 8.0, b.z)
    }

    #[test]
    fn a_climb_is_slower_than_a_walk_and_faster_with_picks() {
        let (bare, bare_up) = up_the_rock(CLIMB);
        let (picks, picks_up) = up_the_rock(CLIMB_PICKS);
        let walked = 20.0 * 5.0 / TICK_HZ as f32;
        assert!(bare_up > 0.5, "it climbs: {bare_up}");
        assert!(bare < walked * 0.2, "{bare} of {walked}");
        assert!(picks > bare * 2.0 && picks_up > bare_up * 2.0, "{picks} vs {bare}");
        assert!(picks < walked * 0.5);
    }

    #[test]
    fn a_beast_turns_back_from_a_cliff_but_walks_a_hill() {
        let cliff = land(|x| (3.0 * (x - 8.0)).max(0.0));
        let mut b = standing(&cliff, 6.0);
        for _ in 0..40 {
            b = prowl(b, b.pos + Vec2::new(0.3, 0.0), 0.5, Gait::Walk, &cliff);
        }
        assert!(b.z < 0.5 && b.pos.x < 8.5, "{b:?}");

        let hill = land(|x| 0.5 * x);
        let mut b = standing(&hill, 6.0);
        for _ in 0..40 {
            b = prowl(b, b.pos + Vec2::new(0.3, 0.0), 0.5, Gait::Walk, &hill);
        }
        assert!(b.pos.x > 17.0 && b.z == hill.height(b.pos).expect("loaded"), "{b:?}");
    }

    #[test]
    fn a_flyer_holds_its_height_over_a_cliff_and_never_falls() {
        let map = land(|x| if x <= 16.0 { 12.0 } else { 0.0 });
        let fly = Motion {
            gait: Gait::Fly { cruise: 4.0 },
            ..Motion::walk(5.0)
        };
        let mut b = Body { z: 16.0, ..standing(&map, 12.0) };
        let mut lowest_over = f32::INFINITY;
        for _ in 0..70 {
            let (next, landed) = step(b, &east(1.0, false), fly, &map);
            assert_eq!(landed, None);
            b = next;
            lowest_over = lowest_over.min(b.z - map.height(b.pos).expect("loaded"));
        }
        assert!(b.pos.x > 29.0, "{b:?}");
        assert!(lowest_over >= 3.9, "dipped to {lowest_over} over the ground");
        assert!((b.z - 4.0).abs() < 0.2, "settles at cruise: {}", b.z);
    }

    #[test]
    fn ground_not_yet_loaded_holds_you_up() {
        let map = Map::new(1);
        let mut b = Body { z: 7.0, ..Body::default() };
        for _ in 0..40 {
            b = step(b, &east(1.0, false), Motion::walk(5.0), &map).0;
        }
        assert_eq!(b.z, 7.0);
    }
}
