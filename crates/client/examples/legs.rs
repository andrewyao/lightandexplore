//! Renders a contact sheet of every leg's theme, so a change to how the
//! road between towns looks can be judged by eye.
//!
//! cargo run --release -p client --example legs -- <out.png>
//!
//! One row per theme: the follow camera behind a hero on the road, a wide
//! view from high behind, and a low one from the verge, where what grows
//! underfoot shows. In a valley the hero stands by the robe rack short of
//! the cliff's lip, another glides over the valley, and its beasts graze
//! the floor.

use std::collections::BTreeSet;
use std::path::PathBuf;

use client::draw::{Painter, follow};
use client::gait::Gaits;
use lightrender::{Offscreen, View, write_png};
use game::geom::yaw_toward;
use game::stats::Class;
use game::world::{ChunkKey, Map, Route, Theme};
use game::{ActorId, ActorState, Body, Look, ViewState};
use glam::Vec3;

const SHOT: [u32; 2] = [640, 360];

/// A world whose road has `theme` early on, the leg it is on, and where on
/// that leg to stand, from 0 at its start to 1 at its town.
fn find(theme: Theme) -> (u64, usize, f32) {
    let along = match theme {
        Theme::SnowPeak => 0.32,
        // Short of the river's near bank, looking across.
        Theme::River => 0.4,
        _ => 0.5,
    };
    (0..)
        .find_map(|seed| {
            let n = Route::new(seed).legs.iter().enumerate().skip(1).take(10).find(|(_, t)| **t == theme)?.0;
            Some((seed, n, along))
        })
        .expect("some world has it")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = PathBuf::from(std::env::args().nth(1).ok_or("usage: legs <out.png>")?);
    let mut off = Offscreen::new(art::installed(), SHOT)?;
    // Every leg's pack, as the game would have fetched it on the way.
    for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../art/assets/packs"))? {
        off.load_pack(&std::fs::read(entry?.path())?).map_err(|e| format!("{e:?}"))?;
    }
    let rows = Theme::ALL.len() as u32;
    let width = 3 * SHOT[0];
    let mut sheet = vec![0u8; (width * SHOT[1] * rows * 4) as usize];
    for (row, theme) in Theme::ALL.into_iter().enumerate() {
        let (seed, n, along) = find(theme);
        let mut map = Map::new(seed);
        let route = map.route.clone();
        let (a, b) = (route.towns[n - 1], route.towns[n]);
        // Walk the path to the point `along` of the way by distance.
        let pts = &route.path[4 * (n - 1)..=4 * n];
        let total: f32 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
        let mut left = total * along;
        let (mut at, mut dir) = (a, (b - a).normalize_or_zero());
        for w in pts.windows(2) {
            let d = w[0].distance(w[1]);
            if left <= d {
                dir = (w[1] - w[0]).normalize_or_zero();
                at = w[0] + dir * left;
                break;
            }
            left -= d;
        }
        let valley = route.valleys.get(&n).copied();
        if let Some(v) = valley {
            dir = v.ahead;
            at = v.center + v.ahead * (v.rims().0 - 8.0);
        }
        for k in ChunkKey::of(at).around(4) {
            map.ensure(k);
        }
        let z = map.height(at).unwrap_or(0.0);
        let yaw = yaw_toward(dir);
        let me = ActorState {
            id: ActorId(1),
            look: Look::Hero {
                class: Class::Fighter,
                female: false,
                weapon: None,
                shield: false,
                weapon_glow: 0,
                wheels: false,
            },
            body: Body {
                pos: at,
                yaw,
                z,
                ..Body::default()
            },
            hp: 100,
            level: 1,
            flags: 0,
            name: 0,
        };
        // The leg's guardian and its kin, a few strides ahead.
        let (guardian, kin) = game::beast::Species::guardian_of(theme);
        let beast = |id: u32, species, ahead: f32, side: f32| {
            let pos = at + dir * ahead + game::Vec2::new(-dir.y, dir.x) * side;
            ActorState {
                id: ActorId(id),
                look: Look::Beast(species),
                body: Body {
                    pos,
                    yaw: yaw + std::f32::consts::PI,
                    z: map.height(pos).unwrap_or(z),
                    ..Body::default()
                },
                hp: 100,
                level: 1,
                flags: 0,
                name: 0,
            }
        };
        let mut others = match valley {
            Some(_) => vec![beast(2, kin, 34.0, -4.0), beast(3, kin, 37.0, 3.0), beast(4, guardian, 42.0, 0.0)],
            None => vec![beast(2, kin, 5.0, -2.0), beast(3, kin, 6.0, 2.5), beast(4, guardian, 9.0, 0.0)],
        };
        if valley.is_some() {
            let pos = at + dir * 16.0 + game::Vec2::new(-dir.y, dir.x) * 2.0;
            others.push(ActorState {
                id: ActorId(5),
                look: Look::Hero {
                    class: Class::Archer,
                    female: true,
                    weapon: None,
                    shield: false,
                    weapon_glow: 0,
                    wheels: false,
                },
                body: Body {
                    pos,
                    yaw,
                    z: z - 3.0,
                    gliding: true,
                    ..Body::default()
                },
                hp: 100,
                level: 1,
                flags: 0,
                name: 0,
            });
        }
        let opened = BTreeSet::new();
        let view = ViewState {
            you: me.id,
            host: None,
            me: Some(me),
            others,
            flights: Vec::new(),
            loot: &[],
            map: &map,
            towns: &route.towns,
            roster: &[],
            party: None,
            sheet: None,
            vitals: None,
            opened: &opened,
        };
        let mut gaits = Gaits::default();
        gaits.update(view.me.iter().chain(view.others.iter()), &map, 0.0);
        // A while on, so a glider has spread its robe.
        gaits.update(view.me.iter().chain(view.others.iter()), &map, 1000.0);
        let mut painter = Painter::default();
        painter.paint(&view, &gaits, yaw, 0.0, false);
        for (id, land) in painter.land() {
            if let Some(t) = land {
                off.set_terrain(id, &t);
            }
        }
        let eye = Vec3::new(at.x, z, at.y);
        let ahead = Vec3::new(dir.x, 0.0, dir.y);
        let side = Vec3::new(-dir.y, 0.0, dir.x);
        let views = match valley {
            // Across the valley from off the road, then close behind the
            // glider.
            Some(_) => {
                let glider = eye + ahead * 16.0 + side * 2.0 - Vec3::Y * 3.0;
                let middle = eye + ahead * 34.0 - Vec3::Y * 14.0;
                [
                    follow(me.body, z, yaw, 0.0).view(off.aspect()),
                    View::look(middle - side * 40.0 - ahead * 55.0 + Vec3::Y * 45.0, middle + ahead * 10.0, off.aspect()),
                    View::look(glider - ahead * 2.2 + side * 0.8 + Vec3::Y * 2.4, glider + Vec3::Y * 0.9, off.aspect()),
                ]
            }
            None => [
                follow(me.body, z, yaw, 0.0).view(off.aspect()),
                View::look(eye - ahead * 30.0 + Vec3::Y * 22.0, eye + ahead * 25.0, off.aspect()),
                View::look(eye + side * 3.5 + Vec3::Y * 1.4, eye + side * 9.0 + ahead * 12.0, off.aspect()),
            ],
        };
        for (col, v) in views.iter().enumerate() {
            let rgba = off.render(v, &painter.draw(0.0));
            for y in 0..SHOT[1] {
                let s = (y * SHOT[0] * 4) as usize;
                let d = (((row as u32 * SHOT[1] + y) * width + col as u32 * SHOT[0]) * 4) as usize;
                sheet[d..d + (SHOT[0] * 4) as usize].copy_from_slice(&rgba[s..s + (SHOT[0] * 4) as usize]);
            }
        }
        println!("{:?}: seed {seed}, leg {n}, {:?}, {} models", theme, at, painter.models.len());
        for k in ChunkKey::of(at).around(4) {
            off.drop_terrain(((k.x as u32 as u64) << 32) | u64::from(k.z as u32));
        }
    }
    write_png(&out, [width, SHOT[1] * rows], &sheet)?;
    println!("wrote {}", out.display());
    Ok(())
}
