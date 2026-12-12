//! One fixed step of walking, shared by the room, its bots and beasts, and
//! the client's prediction.

use crate::geom::{Footprint, Vec2, facing, right};
use crate::item::Equipment;
use crate::model::{Body, Input, TICK_HZ};
use crate::world::{Footing, Map, Pool};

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
/// How many times as fast wind fire wheels roll over the ground as feet
/// walk it. They lend nothing on a climb or afloat.
pub const WHEELS: f32 = 2.5;
/// Ground dropping more than this in one step leaves you in the air.
pub const STEP_DOWN: f32 = 0.5;
/// A fall from higher than this hurts.
pub const SAFE_FALL: f32 = 4.0;
/// Share of full health lost per metre fallen past `SAFE_FALL`.
pub const FALL_HURT: f32 = 0.12;

/// Share of full health lava burns away each second.
pub const LAVA_BURN: f32 = 0.1;
/// Share of full health swimming wears away each second: half what
/// resting heals, so a swimmer out of a fight still mends, slowly.
pub const SWIM_TIRE: f32 = 0.01;
/// Swimming speed as a share of walking speed.
pub const SWIM: f32 = 0.5;
/// How far under the surface a swimmer's feet hang.
pub const WADE: f32 = 1.2;
/// The fastest a body glides, metres per second.
pub const MAX_GLIDE: f32 = 15.0;

/// A flying robe fills once a fall outpaces the hardest the body could
/// jump by this much, metres per second: no jump on level ground opens it.
pub const OPEN_MARGIN: f32 = 1.5;
/// How fast an open robe brings the fall to its sink, per second.
const SETTLE: f32 = 6.0;
/// How fast full grip would turn a glide to the input, per second.
const TURN: f32 = 2.0;
/// A flying robe's steady descent and the way it keeps on, metres per
/// second.
pub const ROBE_SINK: f32 = 1.2;
pub const ROBE_AIRSPEED: f32 = 9.0;
/// The grip a flying robe nears with level but never reaches.
pub const MAX_GRIP: f32 = 0.9;
/// Levels over which a robe's grip closes most of the way to `MAX_GRIP`.
const GRIP_LEVELS: f32 = 20.0;
/// Higher than this over the ground, nothing standing on it is in the way
/// of a glide: trees, walls, and houses all stand lower.
const TREETOPS: f32 = 12.0;
/// The grip that frees the hands aloft for weapon and skills.
pub const ARMED_GRIP: f32 = 0.3;

const DT: f32 = 1.0 / TICK_HZ as f32;

/// How a slick footing moves a body: what input pushes, what drags, and
/// how much of the slope's pull it feels.
struct Slick {
    push: f32,
    drag: f32,
    pull: f32,
}

fn slick(f: Footing) -> Option<Slick> {
    match f {
        Footing::Ground => None,
        Footing::Snow => Some(Slick {
            push: 2.2,
            drag: 0.35,
            pull: 0.6,
        }),
        Footing::Ice => Some(Slick {
            push: 3.0,
            drag: 0.8,
            pull: 0.25,
        }),
    }
}

/// Where a swimmer's feet hang at `p`, if the water there is deeper than
/// that.
pub fn float_at(map: &Map, p: Vec2) -> Option<f32> {
    match map.pool_at(p)? {
        (Pool::Water, level) if map.height(p)? < level - WADE => Some(level - WADE),
        _ => None,
    }
}

/// Whether `body` is swimming.
pub fn swimming(map: &Map, body: Body) -> bool {
    float_at(map, body.pos).is_some_and(|f| body.z <= f + ON_GROUND)
}

/// What `body` stands in, under its surface.
pub fn standing_in(map: &Map, body: Body) -> Option<Pool> {
    map.pool_at(body.pos).filter(|(_, level)| body.z < *level).map(|(pool, _)| pool)
}

/// Which way, and how steeply, the land falls away at `p`.
fn downhill(map: &Map, p: Vec2, z: f32) -> Vec2 {
    let h = |d: Vec2| map.height(p + d).unwrap_or(z);
    let e = 0.5;
    Vec2::new(h(Vec2::new(-e, 0.0)) - h(Vec2::new(e, 0.0)), h(Vec2::new(0.0, -e)) - h(Vec2::new(0.0, e))) * (1.0 / (2.0 * e))
}

fn capped(v: Vec2) -> Vec2 {
    let l = v.length();
    if l > MAX_GLIDE { v * (MAX_GLIDE / l) } else { v }
}
const ON_GROUND: f32 = 1e-3;

/// How something gets about.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Gait {
    /// Keeps to dry ground: no deep water, no lava.
    Walk,
    /// Walks, through lava too.
    Lava,
    /// Swims deep water and walks the banks.
    Swim,
    /// Hovers `cruise` metres over the ground and never falls.
    Fly { cruise: f32 },
}

/// How something borne on the air moves once aloft: a flying robe opened
/// over a drop, or one day an eagle.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Wings {
    /// Steady descent aloft, metres per second: 0 holds height, and below
    /// 0 rises.
    pub sink: f32,
    /// In [0, 1): how much the input turns and pushes the glide.
    pub steer: f32,
    /// The least way kept on along the heading, metres per second.
    pub airspeed: f32,
}

impl Wings {
    /// A flying robe of `level`.
    pub fn robe(level: u8) -> Wings {
        Wings {
            sink: ROBE_SINK,
            steer: grip(level),
            airspeed: ROBE_AIRSPEED,
        }
    }
}

/// How well a flying robe of `level` answers its bearer: 0 at level 1,
/// nearing `MAX_GRIP` and never reaching it.
pub fn grip(level: u8) -> f32 {
    MAX_GRIP * (1.0 - (-f32::from(level.saturating_sub(1)) / GRIP_LEVELS).exp())
}

/// Whether a glide at `grip` leaves the hands free for weapon and skills.
pub fn armed(grip: f32) -> bool {
    grip >= ARMED_GRIP
}

/// The share of dexterity kept while gliding at `grip`.
pub fn poise(grip: f32) -> f32 {
    0.5 + 0.5 * grip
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
    /// Share of `speed` kept afloat.
    pub swim: f32,
    pub gait: Gait,
    /// What bears it up once it falls fast enough.
    pub wings: Option<Wings>,
}

impl Motion {
    pub fn walk(speed: f32) -> Motion {
        Motion {
            speed,
            jump: 1.0,
            climb: CLIMB,
            swim: SWIM,
            gait: Gait::Walk,
            wings: None,
        }
    }

    /// A hero's, the room's and the replica's alike, wearing `gear` and
    /// carrying a flying robe of level `robe` if any.
    pub fn hero(speed: f32, leaping: bool, gear: &Equipment, robe: Option<u8>) -> Motion {
        let roll = if gear.rolls() { WHEELS } else { 1.0 };
        Motion {
            speed: speed * roll,
            jump: if leaping { LEAP } else { 1.0 },
            climb: if gear.climbs() { CLIMB_PICKS } else { CLIMB } / roll,
            swim: SWIM / roll,
            wings: robe.map(Wings::robe),
            ..Motion::walk(speed)
        }
    }

    /// The fall past which its wings open.
    fn opening(self) -> f32 {
        JUMP_SPEED * self.jump + OPEN_MARGIN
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
    let yaw = input.yaw;
    if let Gait::Fly { cruise } = m.gait {
        let pos = slide(body.pos, body.pos + dir * (m.speed * DT), BODY_RADIUS, map);
        let z = hover(body.z, ground(pos, body.z), cruise);
        return (
            Body {
                pos,
                yaw,
                z,
                vz: 0.0,
                glide: Vec2::ZERO,
                gliding: false,
            },
            None,
        );
    }
    if body.gliding
        && let Some(w) = m.wings
    {
        return soar(body, dir, yaw, w, map);
    }
    let (mut z, mut vz) = (body.z, body.vz);
    let here = ground(body.pos, z);

    // Afloat: paddle at half pace with the feet hanging under the surface,
    // and wade out where the bed rises to meet them.
    if vz <= 0.0 && float_at(map, body.pos).is_some_and(|f| z <= f + ON_GROUND) {
        let pos = slide(body.pos, body.pos + dir * (m.speed * m.swim * DT), BODY_RADIUS, map);
        let z = match float_at(map, pos) {
            Some(f) => f,
            None => ground(pos, z),
        };
        return (
            Body {
                pos,
                yaw,
                z,
                vz: 0.0,
                glide: Vec2::ZERO,
                gliding: false,
            },
            None,
        );
    }

    let standing = vz <= 0.0 && z <= here + ON_GROUND;
    let slick = slick(map.footing(body.pos)).filter(|_| standing);
    // On skis or ice the body keeps its way on, pushed by input and pulled
    // downhill; in the air it keeps whatever it had.
    let glide = match &slick {
        Some(s) => {
            let pull = downhill(map, body.pos, z) * (GRAVITY * s.pull);
            capped((body.glide + (dir * s.push + pull) * DT) * (1.0 - s.drag * DT))
        }
        None if standing => Vec2::ZERO,
        None => body.glide,
    };
    let want = if glide == Vec2::ZERO { dir * (m.speed * DT) } else { glide * DT };
    let mut pos = slide(body.pos, body.pos + want, BODY_RADIUS, map);
    // What a wall took off the slide, it takes off the way on.
    let glide = if glide == Vec2::ZERO { glide } else { (pos - body.pos) * (1.0 / DT) };
    if standing {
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
            return (
                Body {
                    pos,
                    yaw,
                    z: g,
                    vz: 0.0,
                    glide,
                    gliding: false,
                },
                None,
            );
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
    if let Some(end) = alight(pos, yaw, z, vz, glide, g, map) {
        return end;
    }
    match m.wings {
        Some(w) if vz < -m.opening() => {
            // The robe catches the way the body had, and never less than
            // its airspeed along the heading.
            let way = (pos - body.pos) * (1.0 / DT);
            let heading = if way.length() > 0.1 { way.normalize_or_zero() } else { facing(yaw) };
            let glide = capped(way + heading * (w.airspeed - way.dot(heading)).max(0.0));
            (
                Body {
                    pos,
                    yaw,
                    z,
                    vz,
                    glide,
                    gliding: true,
                },
                None,
            )
        }
        _ => (
            Body {
                pos,
                yaw,
                z,
                vz,
                glide,
                gliding: false,
            },
            None,
        ),
    }
}

/// Where a body coming down to `z` over ground `g` at `pos` ends: afloat
/// in deep water, which breaks any fall; or on the ground, having fallen
/// as far as `vz` says. `None` while it is still in the air.
fn alight(pos: Vec2, yaw: f32, z: f32, vz: f32, glide: Vec2, g: f32, map: &Map) -> Option<(Body, Option<f32>)> {
    if let Some(f) = float_at(map, pos)
        && z <= f
    {
        return Some((
            Body {
                pos,
                yaw,
                z: f,
                vz: 0.0,
                glide: Vec2::ZERO,
                gliding: false,
            },
            Some(0.0),
        ));
    }
    (z <= g).then(|| {
        (
            Body {
                pos,
                yaw,
                z: g,
                vz: 0.0,
                glide,
                gliding: false,
            },
            Some(fallen(vz)),
        )
    })
}

/// One tick borne on `w`: the fall eases to its sink, the way holds, and
/// the input turns it as far as the wings' steer allows. It comes down so
/// slowly that landing hurts nothing.
fn soar(body: Body, dir: Vec2, yaw: f32, w: Wings, map: &Map) -> (Body, Option<f32>) {
    let mut glide = body.glide;
    if dir != Vec2::ZERO {
        glide = glide + (dir * w.airspeed - glide) * (w.steer * TURN * DT);
    }
    let vz = body.vz + (-w.sink - body.vz) * (SETTLE * DT);
    let z = body.z + vz * DT;
    let to = body.pos + glide * DT;
    let over = body.z - map.height(body.pos).unwrap_or(body.z);
    let mut pos = if over > TREETOPS { to } else { slide(body.pos, to, BODY_RADIUS, map) };
    let mut g = map.height(pos).unwrap_or(z);
    if g > z + STEP_DOWN {
        pos = body.pos;
        g = map.height(pos).unwrap_or(z);
    }
    // What a wall took off the slide, it takes off the way on.
    let glide = (pos - body.pos) * (1.0 / DT);
    alight(pos, yaw, z, vz, glide, g, map).unwrap_or((
        Body {
            pos,
            yaw,
            z,
            vz,
            glide,
            gliding: true,
        },
        None,
    ))
}

/// Moves a beast of `radius` toward `to`. A walker turns back from any rise
/// a hero would have to climb and otherwise keeps to the ground, however
/// far it drops.
pub fn prowl(body: Body, to: Vec2, radius: f32, gait: Gait, map: &Map) -> Body {
    let pos = slide(body.pos, to, radius, map);
    let g = map.height(pos).unwrap_or(body.z);
    let float = float_at(map, pos);
    let lava = matches!(map.pool_at(pos), Some((Pool::Lava, _)));
    match gait {
        Gait::Walk | Gait::Lava | Gait::Swim => {
            let shy = match gait {
                Gait::Walk => float.is_some() || lava,
                Gait::Lava => float.is_some(),
                _ => lava,
            };
            // From the feet, which float over the bed in deep water.
            let here = body.z;
            if shy || (float.is_none() && g - here > WALK_SLOPE * pos.distance(body.pos)) {
                return body;
            }
            Body {
                pos,
                z: float.unwrap_or(g),
                vz: 0.0,
                ..body
            }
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
    use crate::world::{Biome, Chunk, ChunkKey, HEIGHT_SIDE, HEIGHT_STEP, Pool, PropKind, Theme};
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

    /// A world of one chunk of `theme`, far from any town, whose land at
    /// `(x, z)` metres from its corner is `height`, flooded below `pool`;
    /// and its corner.
    fn themed(theme: Theme, pool: Option<(Pool, f32)>, height: impl Fn(f32, f32) -> f32) -> (Map, Vec2) {
        let mut map = Map::new(1);
        let key = (5..)
            .map(|i| ChunkKey::new(i * 7, -i * 5))
            .find(|k| map.route.nearest_town(k.center()).1 > 80.0)
            .expect("somewhere out of town");
        let mut heights = Vec::new();
        for z in 0..HEIGHT_SIDE {
            for x in 0..HEIGHT_SIDE {
                heights.push(height(x as f32 * HEIGHT_STEP, z as f32 * HEIGHT_STEP));
            }
        }
        map.insert(Chunk {
            key,
            theme,
            biome: Biome::Meadow,
            props: Vec::new(),
            roads: Vec::new(),
            sites: Vec::new(),
            spawns: Vec::new(),
            heights,
            pool,
        });
        (map, key.origin())
    }

    fn at(map: &Map, p: Vec2) -> Body {
        Body {
            pos: p,
            z: map.height(p).expect("loaded"),
            ..Body::default()
        }
    }

    fn still(yaw: f32) -> Input {
        Input {
            tick: Tick(1),
            yaw,
            ..Input::default()
        }
    }

    #[test]
    fn a_skier_gathers_speed_down_a_slope_and_stops_on_bare_ground() {
        // Falling half a metre per metre toward +z.
        let (map, o) = themed(Theme::SnowPeak, None, |_, z| 30.0 - 0.5 * z);
        let mut b = at(&map, o + Vec2::new(16.0, 2.0));
        let mut speeds = Vec::new();
        for _ in 0..40 {
            b = step(b, &still(0.0), Motion::walk(5.0), &map).0;
            speeds.push(b.glide.length());
        }
        assert!(speeds.windows(2).all(|w| w[1] >= w[0]), "{speeds:?}");
        assert!(speeds[39] > 5.0, "faster than a walk: {}", speeds[39]);
        assert!(b.glide.y > 0.0 && b.pos.y > o.y + 6.0, "downhill: {b:?}");

        let (flat, o) = themed(Theme::Grassland, None, |_, _| 5.0);
        let b = Body {
            glide: Vec2::new(0.0, 8.0),
            ..at(&flat, o + Vec2::new(16.0, 16.0))
        };
        let next = step(b, &still(0.0), Motion::walk(5.0), &flat).0;
        assert_eq!(next.glide, Vec2::ZERO, "bare ground stops a skier dead");
    }

    #[test]
    fn ice_slides_on_after_the_push_stops() {
        let (map, o) = themed(Theme::IceCave, None, |_, _| 5.0);
        let mut b = at(&map, o + Vec2::new(2.0, 16.0));
        for _ in 0..20 {
            b = step(b, &walk(FRAC_PI_2), Motion::walk(5.0), &map).0;
        }
        let pushed = b.glide.length();
        assert!(pushed > 0.5 && pushed < 5.0, "ice starts slowly: {pushed}");
        let from = b.pos;
        for _ in 0..10 {
            b = step(b, &still(FRAC_PI_2), Motion::walk(5.0), &map).0;
        }
        assert!(b.pos.x - from.x > 0.3, "still sliding: {b:?}");
        assert!(b.glide.length() < pushed, "and slowing");
    }

    #[test]
    fn a_swimmer_floats_at_half_pace_and_wades_out_up_the_bank() {
        // A channel across x, 3 m under a surface at 5, its banks rising to
        // dry land either side.
        let bed = |x: f32, _| 5.4 - 3.4 * (1.0 - ((x - 16.0).abs() / 10.0).min(1.0));
        let (map, o) = themed(Theme::River, Some((Pool::Water, 5.0)), bed);
        let mut b = Body {
            pos: o + Vec2::new(16.0, 16.0),
            z: 5.0 - WADE,
            ..Body::default()
        };
        assert!(swimming(&map, b));
        let from = b.pos;
        b = step(b, &walk(FRAC_PI_2), Motion::walk(5.0), &map).0;
        assert!(((b.pos.x - from.x) - 5.0 * SWIM / 20.0).abs() < 1e-4, "half pace: {b:?}");
        assert_eq!(b.z, 5.0 - WADE, "afloat");
        for _ in 0..200 {
            if b.pos.x > o.x + 28.0 {
                break;
            }
            b = step(b, &walk(FRAC_PI_2), Motion::walk(5.0), &map).0;
        }
        assert!(!swimming(&map, b) && b.pos.x > o.x + 27.0, "out on the far bank: {b:?}");
        assert_eq!(b.z, map.height(b.pos).expect("loaded"));

        // Jumping in from high up hurts nothing.
        let high = Body {
            pos: from,
            z: 30.0,
            ..Body::default()
        };
        let mut fell = None;
        let mut b = high;
        for _ in 0..80 {
            let (next, landed) = step(b, &still(0.0), Motion::walk(5.0), &map);
            b = next;
            fell = fell.or(landed);
        }
        assert_eq!(fell, Some(0.0), "water breaks the fall");
        assert!(swimming(&map, b));
    }

    #[test]
    fn walkers_balk_at_water_and_lava_but_their_own_kind_go_in() {
        let bed = |x: f32, _| 5.4 - 3.4 * (1.0 - ((x - 16.0).abs() / 10.0).min(1.0));
        let (river, o) = themed(Theme::River, Some((Pool::Water, 5.0)), bed);
        let prowled = |gait: Gait, map: &Map, from: Vec2, ticks: usize| {
            let mut b = at(map, from);
            for _ in 0..ticks {
                b = prowl(b, b.pos + Vec2::new(0.3, 0.0), 0.5, gait, map);
            }
            b
        };
        let wolf = prowled(Gait::Walk, &river, o + Vec2::new(2.0, 16.0), 60);
        assert!(float_at(&river, wolf.pos).is_none() && wolf.pos.x < o.x + 16.0, "a wolf stays ashore: {wolf:?}");
        let croc = prowled(Gait::Swim, &river, o + Vec2::new(2.0, 16.0), 100);
        assert!(croc.pos.x > o.x + 26.0, "a crocodile swims across and climbs out: {croc:?}");
        let mid = prowled(Gait::Swim, &river, o + Vec2::new(2.0, 16.0), 45);
        assert_eq!(Some(mid.z), float_at(&river, mid.pos), "afloat midstream");

        let (lava, o) = themed(Theme::LavaCave, Some((Pool::Lava, 4.0)), |x, _| if x < 16.0 { 5.0 } else { 3.0 });
        let wolf = prowled(Gait::Walk, &lava, o + Vec2::new(8.0, 8.0), 60);
        assert!(wolf.pos.x < o.x + 16.0, "a wolf keeps off the lava: {wolf:?}");
        let golem = prowled(Gait::Lava, &lava, o + Vec2::new(8.0, 8.0), 60);
        assert!(golem.pos.x > o.x + 20.0, "a lava guardian walks in: {golem:?}");
    }

    #[test]
    fn lava_is_waded_in_and_said_to_be() {
        let (map, o) = themed(Theme::LavaCave, Some((Pool::Lava, 4.0)), |x, _| if x < 16.0 { 5.0 } else { 3.0 });
        assert_eq!(standing_in(&map, at(&map, o + Vec2::new(8.0, 8.0))), None);
        assert_eq!(standing_in(&map, at(&map, o + Vec2::new(24.0, 8.0))), Some(Pool::Lava));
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
            .filter(|p| matches!(p.kind, PropKind::Tree(_) | PropKind::Pine(_) | PropKind::Post(_)))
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
        let heights = (0..HEIGHT_SIDE * HEIGHT_SIDE).map(|i| rise((i % HEIGHT_SIDE) as f32 * HEIGHT_STEP)).collect();
        map.insert(Chunk {
            key: ChunkKey::new(0, 0),
            theme: Theme::Grassland,
            biome: Biome::Hills,
            props: Vec::new(),
            roads: Vec::new(),
            sites: Vec::new(),
            spawns: Vec::new(),
            heights,
            pool: None,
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
        let leap = Motion::hero(5.0, true, &Equipment::default(), None);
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
    fn wind_fire_wheels_roll_far_faster_but_climb_and_swim_no_faster() {
        use crate::item::{Base, Item, Slot};
        let mut wheels = Equipment::default();
        wheels.put(Slot::Boots, Item::plain(Base::WindFireWheels, 1));
        let (feet, rolling) = (Motion::hero(5.0, false, &Equipment::default(), None), Motion::hero(5.0, false, &wheels, None));

        let map = Map::new(1);
        let b = step(Body::default(), &walk(0.0), rolling, &map).0;
        assert!((b.pos.y - 0.25 * WHEELS).abs() < 1e-5, "rolled {}", b.pos.y);
        assert_eq!(rolling.speed * rolling.climb, feet.speed * feet.climb);
        assert_eq!(rolling.speed * rolling.swim, feet.speed * feet.swim);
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
        let mut b = Body {
            z: 16.0,
            ..standing(&map, 12.0)
        };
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

    /// A strip of `n` chunks east from the origin whose ground at each `x`
    /// is `rise(x)`.
    fn strip(n: i32, rise: impl Fn(f32) -> f32) -> Map {
        let mut map = Map::new(1);
        for i in 0..n {
            let key = ChunkKey::new(i, 0);
            let heights = (0..HEIGHT_SIDE * HEIGHT_SIDE)
                .map(|j| rise(key.origin().x + (j % HEIGHT_SIDE) as f32 * HEIGHT_STEP))
                .collect();
            map.insert(Chunk {
                key,
                theme: Theme::Grassland,
                biome: Biome::Hills,
                props: Vec::new(),
                roads: Vec::new(),
                sites: Vec::new(),
                spawns: Vec::new(),
                heights,
                pool: None,
            });
        }
        map
    }

    /// Walks east off a 30 m cliff at x = 16 with `robe`, holding `input`
    /// once the robe opens: where it landed, the fall it landed from, and
    /// whether it ever glided.
    fn off_the_cliff(robe: Option<u8>, input: &Input) -> (Body, Option<f32>, bool) {
        let map = strip(12, |x| if x <= 16.0 { 30.0 } else { 0.0 });
        let m = Motion::hero(5.0, false, &Equipment::default(), robe);
        let mut b = standing(&map, 12.0);
        let mut glided = false;
        for _ in 0..2000 {
            let input = if b.gliding { input } else { &east(1.0, false) };
            let (next, landed) = step(b, input, m, &map);
            b = next;
            glided |= b.gliding;
            if landed.is_some() {
                assert!(!b.gliding, "it closes on landing");
                return (b, landed, glided);
            }
        }
        panic!("never landed: {b:?}");
    }

    #[test]
    fn a_flying_robe_glides_off_a_cliff_far_out_and_down_softly() {
        let (bare, fell, glided) = off_the_cliff(None, &still(FRAC_PI_2));
        assert!(!glided && fell.is_some_and(|f| f > 25.0), "bare hands drop like a stone: {fell:?}");
        assert!(bare.pos.x < 25.0, "{bare:?}");

        let (robed, fell, glided) = off_the_cliff(Some(1), &still(FRAC_PI_2));
        assert!(glided);
        assert!(fell.is_some_and(|f| f < 0.5), "a soft landing: {fell:?}");
        assert!(robed.pos.x > 16.0 + 150.0, "far out: {robed:?}");
        assert!((robed.pos.y - 16.0).abs() < 1e-3, "straight on: {robed:?}");
    }

    #[test]
    fn a_low_robe_will_not_steer_and_a_high_one_steers_but_never_wholly() {
        let map = strip(12, |_| 0.0);
        let mut aside = east(0.0, false);
        aside.mv = Vec2::new(0.0, 1.0);
        // Two seconds aloft heading east, the input hard aside: how far it
        // drifts, and how much of its eastward way it keeps.
        let turned = |level: u8| {
            let m = Motion::hero(5.0, false, &Equipment::default(), Some(level));
            let mut b = Body {
                gliding: true,
                glide: Vec2::new(ROBE_AIRSPEED, 0.0),
                z: 30.0,
                ..standing(&map, 40.0)
            };
            for _ in 0..2 * TICK_HZ {
                b = step(b, &aside, m, &map).0;
            }
            assert!(b.gliding);
            ((b.pos.y - 16.0).abs(), b.glide.x)
        };
        let (low, _) = turned(1);
        assert!(low < 1e-4, "level 1 holds its course: {low}");
        let (mid, _) = turned(20);
        let (high, kept) = turned(u8::MAX);
        assert!(mid > 2.0 && high > mid, "higher steers harder: {mid} then {high}");
        assert!(kept > 0.1, "even the best robe still carries some of its way: {kept}");
        assert!(grip(1) == 0.0 && grip(u8::MAX) < MAX_GRIP && MAX_GRIP < 1.0);
    }

    #[test]
    fn no_jump_on_level_ground_opens_a_robe_but_a_six_metre_drop_does() {
        let map = land(|_| 3.0);
        for leaping in [false, true] {
            let m = Motion::hero(5.0, leaping, &Equipment::default(), Some(1));
            let mut b = standing(&map, 16.0);
            for _ in 0..80 {
                b = step(b, &east(0.3, true), m, &map).0;
                assert!(!b.gliding, "leaping {leaping}: {b:?}");
            }
        }

        let ledge = strip(4, |x| if x <= 16.0 { 6.0 } else { 0.0 });
        let m = Motion::hero(5.0, false, &Equipment::default(), Some(1));
        let mut b = standing(&ledge, 14.0);
        let mut glided = false;
        for _ in 0..80 {
            b = step(b, &east(1.0, false), m, &ledge).0;
            glided |= b.gliding;
        }
        assert!(glided && b.z == 0.0, "{b:?}");
    }

    #[test]
    fn wings_that_do_not_sink_hold_their_height() {
        let map = strip(12, |_| 0.0);
        let m = Motion {
            wings: Some(Wings {
                sink: 0.0,
                steer: 0.0,
                airspeed: 6.0,
            }),
            ..Motion::walk(5.0)
        };
        let mut b = Body {
            z: 30.0,
            ..standing(&map, 12.0)
        };
        for _ in 0..10 * TICK_HZ {
            b = step(b, &still(FRAC_PI_2), m, &map).0;
        }
        assert!(b.gliding && b.z > 20.0 && b.vz.abs() < 0.01, "{b:?}");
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
