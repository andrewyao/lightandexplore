//! Renders a contact sheet of a town at each stage, so how the towns grow
//! grander down the road can be judged by eye.
//!
//! cargo run --release -p client --example towns -- <out.png>
//!
//! One row per stage: the town from high outside its wall, and from its
//! square looking out past the houses.

use std::collections::BTreeSet;
use std::path::PathBuf;

use client::draw::Painter;
use client::gait::Gaits;
use lightrender::{Offscreen, View, write_png};
use game::stats::Class;
use game::world::{ChunkKey, Map, Stage};
use game::{ActorId, ActorState, Body, Look, ViewState};
use glam::Vec3;

const SHOT: [u32; 2] = [640, 360];
/// A town of each stage, by its number along the road.
const TOWNS: [usize; 4] = [0, 3, 7, 12];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = PathBuf::from(std::env::args().nth(1).ok_or("usage: towns <out.png>")?);
    let mut off = Offscreen::new(art::installed(), SHOT)?;
    for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../art/assets/packs"))? {
        off.load_pack(&std::fs::read(entry?.path())?).map_err(|e| format!("{e:?}"))?;
    }
    let width = 2 * SHOT[0];
    let mut sheet = vec![0u8; (width * SHOT[1] * TOWNS.len() as u32 * 4) as usize];
    for (row, n) in TOWNS.into_iter().enumerate() {
        let mut map = Map::new(7);
        let route = map.route.clone();
        let at = route.towns[n];
        for k in ChunkKey::of(at).around(2) {
            map.ensure(k);
        }
        let z = map.height(at).unwrap_or(0.0);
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
            body: Body { pos: at, z, ..Body::default() },
            hp: 100,
            level: 1,
            flags: 0,
            name: 0,
        };
        let opened = BTreeSet::new();
        let view = ViewState {
            you: me.id,
            host: None,
            me: Some(me),
            others: Vec::new(),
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
        gaits.update(view.me.iter(), &map, 0.0);
        let mut painter = Painter::default();
        painter.paint(&view, &gaits, 0.0, 0.0, false);
        for (id, land) in painter.land() {
            if let Some(t) = land {
                off.set_terrain(id, &t);
            }
        }
        let c = Vec3::new(at.x, z, at.y);
        let views = [
            View::look(c + Vec3::new(30.0, 26.0, 30.0), c, off.aspect()),
            View::look(c + Vec3::new(-2.0, 1.7, -2.0), c + Vec3::new(12.0, 3.5, 10.0), off.aspect()),
        ];
        for (col, v) in views.iter().enumerate() {
            let rgba = off.render(v, &painter.draw(0.0));
            for y in 0..SHOT[1] {
                let s = (y * SHOT[0] * 4) as usize;
                let d = (((row as u32 * SHOT[1] + y) * width + col as u32 * SHOT[0]) * 4) as usize;
                sheet[d..d + (SHOT[0] * 4) as usize].copy_from_slice(&rgba[s..s + (SHOT[0] * 4) as usize]);
            }
        }
        println!("town {n}: {:?}", Stage::of(n));
        for k in ChunkKey::of(at).around(2) {
            off.drop_terrain(((k.x as u32 as u64) << 32) | u64::from(k.z as u32));
        }
    }
    write_png(&out, [width, SHOT[1] * TOWNS.len() as u32], &sheet)?;
    println!("wrote {}", out.display());
    Ok(())
}
