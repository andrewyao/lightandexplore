//! What `window.__lightandexplore.state()` returns: plain JSON for automated
//! browser checks.

use serde::Serialize;

use game::{Look, ViewState};

#[derive(Clone, Debug, Default, Serialize)]
pub struct Probe {
    pub gpu: String,
    pub connected: bool,
    pub you: Option<u32>,
    pub host: bool,
    pub me: Option<Me>,
    pub chunks: usize,
    pub beasts: usize,
    pub heroes: usize,
    pub loot: usize,
    pub party: Vec<u32>,
    pub requests: Vec<u32>,
    pub prompt: Option<String>,
    pub slain: Vec<u16>,
    pub yaw: f32,
    /// The next town's position, to steer toward.
    pub next_town: Option<[f32; 2]>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Me {
    pub x: f32,
    pub z: f32,
    /// Feet height, and the land's under them.
    pub y: f32,
    pub land: Option<f32>,
    pub hp: u32,
    pub max_hp: u32,
    pub blood: u32,
    pub downed: bool,
    pub level: u8,
    pub class: String,
    pub gold: u32,
    pub saved_town: u16,
    pub items: usize,
    pub potions: [u16; 4],
    pub cooldowns: [u16; 3],
}

pub fn probe(view: Option<&ViewState<'_>>, yaw: f32, gpu: &str) -> Probe {
    let Some(v) = view else {
        return Probe {
            gpu: gpu.into(),
            yaw,
            ..Probe::default()
        };
    };
    let me = v.me.map(|m| {
        let vit = v.vitals.unwrap_or_default();
        let sheet = v.sheet;
        Me {
            x: m.body.pos.x,
            z: m.body.pos.y,
            y: m.body.z,
            land: v.map.height(m.body.pos),
            hp: vit.hp,
            max_hp: vit.max_hp,
            blood: vit.blood,
            downed: m.downed(),
            level: m.level,
            class: match m.look {
                Look::Hero { class, .. } => class.name().into(),
                _ => String::new(),
            },
            gold: sheet.map_or(0, |s| s.pack.gold),
            saved_town: sheet.map_or(0, |s| s.saved_town),
            items: sheet.map_or(0, |s| s.pack.items.len()),
            potions: game::item::Potion::ALL.map(|p| sheet.map_or(0, |s| s.pack.potions(p))),
            cooldowns: vit.cooldowns,
        }
    });
    Probe {
        gpu: gpu.into(),
        connected: true,
        you: Some(v.you.0),
        host: v.is_host(),
        me,
        chunks: v.map.len(),
        beasts: v.others.iter().filter(|a| a.is_beast()).count(),
        heroes: v.others.iter().filter(|a| a.is_hero()).count(),
        loot: v.loot.len(),
        party: v.party.map(|p| p.members.iter().map(|m| m.0).collect()).unwrap_or_default(),
        requests: v.party.map(|p| p.requests.iter().map(|r| r.who.0).collect()).unwrap_or_default(),
        prompt: crate::ui::interaction(v).map(|i| i.prompt()),
        slain: v.map.slain.iter().copied().collect(),
        yaw,
        next_town: crate::ui::next_town(v)
            .and_then(|(n, _, _)| v.towns.get(usize::from(n)))
            .map(|t| [t.x, t.y]),
    }
}
