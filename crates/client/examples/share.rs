//! Renders the picture a shared link shows (index.html's og:image): a party
//! on the road, the leg's guardian and its kin waiting ahead.
//!
//! cargo run --release -p client --example share -- share.png [theme]
//! sips -s format jpeg -s formatOptions 85 share.png --out crates/client/share.jpg
//!
//! `theme` is a leg's theme as Debug prints it, Grassland by default.

use std::collections::BTreeSet;
use std::path::PathBuf;

use client::draw::Painter;
use client::gait::Gaits;
use lightrender::{Offscreen, View, write_png};
use game::geom::yaw_toward;
use game::stats::Class;
use game::world::{ChunkKey, Map, Route, Theme};
use game::{ActorId, ActorState, Body, Look, Vec2, ViewState};
use glam::Vec3;

/// What link previews crop to.
const SHOT: [u32; 2] = [1200, 630];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().ok_or("usage: share <out.png> [theme]")?);
    let theme = match args.next() {
        Some(name) => Theme::ALL
            .into_iter()
            .find(|t| format!("{t:?}").eq_ignore_ascii_case(&name))
            .ok_or_else(|| format!("no theme {name}"))?,
        None => Theme::Grassland,
    };
    let mut off = Offscreen::new(art::installed(), SHOT)?;
    for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../art/assets/packs"))? {
        off.load_pack(&std::fs::read(entry?.path())?).map_err(|e| format!("{e:?}"))?;
    }
    let (seed, n) = (0..)
        .find_map(|seed| {
            let n = Route::new(seed).legs.iter().enumerate().skip(1).take(10).find(|(_, t)| **t == theme)?.0;
            Some((seed, n))
        })
        .expect("some world has it");
    let mut map = Map::new(seed);
    let route = map.route.clone();
    // Halfway along the leg, by path points.
    let pts = &route.path[4 * (n - 1)..=4 * n];
    let (at, dir) = (pts[2], (pts[3] - pts[2]).normalize_or_zero());
    for k in ChunkKey::of(at).around(4) {
        map.ensure(k);
    }
    let yaw = yaw_toward(dir);
    let side = Vec2::new(-dir.y, dir.x);
    let actor = |id: u32, look: Look, pos: Vec2, yaw: f32| ActorState {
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
    };
    let hero = |id, class, female, ahead: f32, across: f32| {
        let look = Look::Hero {
            class,
            female,
            weapon: None,
            shield: false,
            weapon_glow: 0,
            wheels: false,
        };
        actor(id, look, at + dir * ahead + side * across, yaw)
    };
    let (guardian, kin) = game::beast::Species::guardian_of(theme);
    let back = yaw + std::f32::consts::PI;
    let me = hero(1, Class::Fighter, false, 0.0, 0.0);
    let others = vec![
        hero(2, Class::Archer, true, -1.6, -1.8),
        hero(3, Class::Healer, true, -1.8, 1.6),
        actor(4, Look::Beast(kin), at + dir * 9.0 - side * 2.5, back),
        actor(5, Look::Beast(kin), at + dir * 10.0 + side * 3.0, back),
        actor(6, Look::Beast(guardian), at + dir * 13.0, back),
    ];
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
            off.set_terrain(id, &t);
        }
    }
    // Low, behind and off to one side of the party, looking past it at the
    // guardian.
    let z = me.body.z;
    let ground = |p: Vec2, up: f32| Vec3::new(p.x, z + up, p.y);
    let eye = ground(at - dir * 5.0 - side * 1.2, 1.9);
    let target = ground(at + dir * 9.0 + side * 0.8, 1.3);
    let rgba = off.render(&View::look(eye, target, off.aspect()), &painter.draw(0.0));
    write_png(&out, SHOT, &rgba)?;
    println!("{theme:?}: seed {seed}, leg {n}; wrote {}", out.display());
    Ok(())
}
