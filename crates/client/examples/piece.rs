//! Renders a contact sheet of one set piece, so a layout can be judged by
//! eye before it ships.
//!
//! cargo run --release -p client --example piece -- crates/game/content/pieces/camp.ron <out.png>
//!
//! One row per theme, the piece pinned beside the road early in a leg of
//! that theme: from the road, and from high behind it. Its beasts and
//! heroes stand where the room would spawn them.

use std::collections::BTreeSet;
use std::path::PathBuf;

use client::draw::Painter;
use client::gait::Gaits;
use lightrender::{Offscreen, View, write_png};
use game::content::{self, Content, Place};
use game::geom::yaw_toward;
use game::stats::Class;
use game::world::{ChunkKey, Map, Route, Spawn, Theme};
use game::{ActorId, ActorState, Body, Look, Vec2, ViewState};
use glam::Vec3;

const SHOT: [u32; 2] = [640, 360];
/// How far from the road a scattered piece is shown: in the open, or on a
/// cave's floor, inside its walls.
const SCATTERED_OFF: f32 = 24.0;
const CAVE_OFF: f32 = 8.0;
/// Short of the middle of a leg, where a river crosses the road.
const ALONG: f32 = 0.3;

/// A world whose road has `theme` within its first ten legs, and that leg.
fn find(theme: Theme) -> (u64, usize) {
    (0..)
        .find_map(|seed| {
            let n = Route::new(seed).legs.iter().enumerate().skip(1).take(10).find(|(_, t)| **t == theme)?.0;
            Some((seed, n))
        })
        .expect("some world has it")
}

fn actor(id: u32, look: Look, pos: Vec2, yaw: f32, map: &Map) -> ActorState {
    ActorState {
        id: ActorId(id),
        look,
        body: Body {
            pos,
            yaw,
            z: map.height(pos).unwrap_or(0.0),
            ..Body::default()
        },
        hp: 100,
        level: 1,
        flags: 0,
        name: 0,
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let usage = "usage: piece <piece.ron> <out.png>";
    let path = PathBuf::from(args.next().ok_or(usage)?);
    let out = PathBuf::from(args.next().ok_or(usage)?);
    let name = path.file_stem().and_then(|s| s.to_str()).ok_or(usage)?.to_owned();

    let mut files = content::embedded();
    files.pieces.retain(|(n, _)| *n != name);
    files.pieces.push((name.clone(), std::fs::read_to_string(&path)?));
    // The content with this piece pinned at `place`, and nothing else
    // hand-placed to crowd it.
    let alone = |place: Place| -> Result<Content, String> {
        let mut c = Content::parse(&files)?;
        let at = c.pieces.iter().position(|p| p.name == name).expect("just added");
        let mut shown = c.pieces.remove(at);
        c.pieces.retain(|p| matches!(p.place, Place::Scatter { .. }));
        shown.place = place;
        c.pieces.push(shown);
        Ok(c)
    };
    let (pinned_off, reach) = {
        let c = Content::parse(&files)?;
        let p = c.pieces.iter().find(|p| p.name == name).expect("just added");
        let off = match p.place {
            Place::Pinned { off, .. } => Some(off),
            Place::Scatter { .. } => None,
        };
        (off, p.reach())
    };

    let mut sheet_off = Offscreen::new(art::installed(), SHOT)?;
    for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../art/assets/packs"))? {
        sheet_off.load_pack(&std::fs::read(entry?.path())?).map_err(|e| format!("{e:?}"))?;
    }
    let rows = Theme::ALL.len() as u32;
    let width = 2 * SHOT[0];
    let mut sheet = vec![0u8; (width * SHOT[1] * rows * 4) as usize];
    for (row, theme) in Theme::ALL.into_iter().enumerate() {
        let (seed, leg) = find(theme);
        let off = pinned_off.unwrap_or(if theme.cave() { CAVE_OFF } else { SCATTERED_OFF });
        content::set(alone(Place::Pinned { leg, along: ALONG, off })?);

        let mut map = Map::new(seed);
        let route = map.route.clone();
        let (anchor, away) = route.beside(leg, ALONG, off).ok_or("leg past the road")?;
        let road = anchor - away * off;
        for k in ChunkKey::of(anchor).around(3) {
            map.ensure(k);
        }
        let yaw = yaw_toward(away);
        let me = actor(
            1,
            Look::Hero {
                class: Class::Fighter,
                female: false,
                weapon: None,
                shield: false,
                weapon_glow: 0,
                wheels: false,
            },
            road - away * 4.0,
            yaw,
            &map,
        );
        let mut others = Vec::new();
        let spawns: Vec<Spawn> = ChunkKey::of(anchor)
            .around(3)
            .iter()
            .filter_map(|k| map.get(*k))
            .flat_map(|c| c.spawns.clone())
            .collect();
        for s in spawns {
            match s {
                Spawn::Pack { species, count, at, .. } if at.distance(anchor) <= reach + 0.1 => {
                    for i in 0..count {
                        let a = f32::from(i) * 2.4;
                        let pos = at + Vec2::new(a.sin(), a.cos()) * if count > 1 { 1.5 } else { 0.0 };
                        others.push(actor(10 + others.len() as u32, Look::Beast(species), pos, yaw + std::f32::consts::PI, &map));
                    }
                }
                Spawn::Hero { class, female, at, .. } if at.distance(anchor) <= reach + 0.1 => {
                    let look = Look::Hero {
                        class,
                        female,
                        weapon: None,
                        shield: false,
                        weapon_glow: 0,
                        wheels: false,
                    };
                    others.push(actor(10 + others.len() as u32, look, at, yaw + std::f32::consts::PI, &map));
                }
                _ => {}
            }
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
        let mut painter = Painter::default();
        painter.paint(&view, &gaits, yaw, 0.0, false);
        for (id, land) in painter.land() {
            if let Some(t) = land {
                sheet_off.set_terrain(id, &t);
            }
        }
        let ground = |p: Vec2| Vec3::new(p.x, map.height(p).unwrap_or(0.0), p.y);
        let target = ground(anchor) + Vec3::Y;
        let back = Vec3::new(away.x, 0.0, away.y);
        let views = [
            View::look(ground(road) + Vec3::Y * 2.5 - back * 3.0, target, sheet_off.aspect()),
            View::look(target - back * (reach + 5.0) + Vec3::Y * (reach + 9.0), target, sheet_off.aspect()),
        ];
        for (col, v) in views.iter().enumerate() {
            let rgba = sheet_off.render(v, &painter.draw(0.0));
            for y in 0..SHOT[1] {
                let s = (y * SHOT[0] * 4) as usize;
                let d = (((row as u32 * SHOT[1] + y) * width + col as u32 * SHOT[0]) * 4) as usize;
                sheet[d..d + (SHOT[0] * 4) as usize].copy_from_slice(&rgba[s..s + (SHOT[0] * 4) as usize]);
            }
        }
        println!("{theme:?}: seed {seed}, leg {leg}, anchor {anchor:?}");
        for k in ChunkKey::of(anchor).around(3) {
            sheet_off.drop_terrain(((k.x as u32 as u64) << 32) | u64::from(k.z as u32));
        }
    }
    write_png(&out, [width, SHOT[1] * rows], &sheet)?;
    println!("wrote {}", out.display());
    Ok(())
}
