//! One fixed step of walking, shared by the room, its bots and beasts, and
//! the client's prediction.

use crate::geom::{Footprint, Vec2, facing, right};
use crate::model::{Body, Input, TICK_HZ};
use crate::world::Map;

/// A hero's radius on the ground.
pub const BODY_RADIUS: f32 = 0.4;

/// Walks `body` one tick by `input` at `speed` metres per second, sliding
/// along whatever blocks it.
pub fn step(body: Body, input: &Input, speed: f32, map: &Map) -> Body {
    let dir = facing(input.yaw) * input.mv.x + right(input.yaw) * input.mv.y;
    let to = body.pos + dir * (speed / TICK_HZ as f32);
    Body {
        pos: slide(body.pos, to, BODY_RADIUS, map),
        yaw: input.yaw,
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
    use crate::world::{ChunkKey, PropKind};

    fn walk(yaw: f32) -> Input {
        Input {
            tick: Tick(1),
            mv: Vec2::new(1.0, 0.0),
            yaw,
            attack: false,
            skill: 0,
        }
    }

    #[test]
    fn open_ground_walks_at_speed() {
        let map = Map::new(1);
        let b = step(Body::default(), &walk(0.0), 5.0, &map);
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
                yaw: 0.0,
            };
            let yaw = crate::geom::yaw_toward(t - b.pos);
            for _ in 0..60 {
                b = step(b, &walk(yaw), 5.0, &map);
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
            yaw: 0.0,
        };
        // Push straight into the wall first, as a player walking at it does.
        for _ in 0..10 {
            let out = crate::geom::yaw_toward(b.pos - c);
            b = step(b, &walk(out), 5.0, map);
        }
        let start = b.pos;
        for _ in 0..40 {
            let out = crate::geom::yaw_toward(b.pos - c);
            // A quarter turn round the town, tipped `lean` outward.
            let yaw = out + std::f32::consts::FRAC_PI_2 - lean;
            b = step(b, &walk(yaw), 5.0, map);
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
}
