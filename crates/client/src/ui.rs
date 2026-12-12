//! What the HUD says, worked out from a `ViewState` with no DOM, so tests
//! cover it.

use std::collections::{BTreeSet, VecDeque};

use game::errand::{Errand, ErrandView, HERD};
use game::item::{Base, Grade, Item, ItemAt, Slot};
use game::stats::{Class, Derived};
use game::world::{ChunkKey, PropKind, TOWN_SAFE};
use game::{ActorId, ActorState, Look, Sheet, Vec2, ViewState, flag};

/// How close a hero must stand to use or talk to something.
pub const REACH: f32 = 3.2;

/// What F would do right now.
#[derive(Clone, Debug, PartialEq)]
pub enum Interact {
    Recruit { id: ActorId, label: String, fee: u32 },
    Use { chunk: ChunkKey, prop: u16, label: String },
    Shop,
    Forge,
    Waystone,
}

impl Interact {
    pub fn prompt(&self) -> String {
        match self {
            Interact::Recruit { label, fee, .. } => format!("F: ask {label} to join ({fee} gold)"),
            Interact::Use { label, .. } => format!("F: {label}"),
            Interact::Shop => "F: trade with the merchant".into(),
            Interact::Forge => "F: forge at the anvil".into(),
            Interact::Waystone => "F: use the waystone".into(),
        }
    }
}

/// The nearest thing you can use or talk to, if any.
pub fn interaction(view: &ViewState<'_>) -> Option<Interact> {
    let me = view.me?;
    if me.downed() {
        return None;
    }
    let pos = me.body.pos;
    let mut best: Option<(f32, Interact)> = None;
    let mut offer = |d: f32, i: Interact| {
        if d <= REACH && best.as_ref().is_none_or(|(bd, _)| d < *bd) {
            best = Some((d, i));
        }
    };
    for a in &view.others {
        let bot = a.flags & flag::BOT != 0 && a.flags & (flag::COMPANION | flag::WARD) == 0;
        if let (true, Look::Hero { class, .. }) = (bot && !a.downed(), a.look) {
            let label = format!("{} the {} (lv {})", game::world::hero_name(a.name), class.name(), a.level);
            let fee = game::recruit_fee(a.level, me.level);
            offer(a.body.pos.distance(pos), Interact::Recruit { id: a.id, label, fee });
        }
    }
    let open_town = in_town(view).is_some();
    let here = ChunkKey::of(pos);
    for k in here.around(1) {
        let Some(c) = view.map.get(k) else { continue };
        for (i, p) in c.props.iter().enumerate() {
            let d = p.pos.distance(pos);
            if d > REACH + 1.5 {
                continue;
            }
            let used = view.opened.contains(&(k, i as u16));
            let (label, kind) = match p.kind {
                PropKind::Chest if !used => ("open the chest".to_string(), None),
                PropKind::Ore(m) if !used => (format!("mine {}", m.name()), None),
                PropKind::Log if !used => ("chop wood".to_string(), None),
                PropKind::Shrine if !used => ("pray at the shrine".to_string(), None),
                PropKind::Stall => (String::new(), Some(Interact::Shop)),
                PropKind::Anvil => (String::new(), Some(Interact::Forge)),
                PropKind::Waystone if open_town => (String::new(), Some(Interact::Waystone)),
                _ => continue,
            };
            let action = kind.unwrap_or(Interact::Use {
                chunk: k,
                prop: i as u16,
                label,
            });
            // Big props are used from their edge.
            offer((d - 1.0).max(0.0), action);
        }
    }
    best.map(|(_, i)| i)
}

/// The town you stand in, if its gate is open.
pub fn in_town(view: &ViewState<'_>) -> Option<u16> {
    let me = view.me?;
    let (n, d) = view
        .towns
        .iter()
        .enumerate()
        .map(|(i, t)| (i, t.distance(me.body.pos)))
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    let n = n as u16;
    (d <= TOWN_SAFE && view.map.gate_open(n)).then_some(n)
}

/// Every other open town a waystone reaches, with its distance from you.
pub fn destinations(view: &ViewState<'_>) -> Vec<(u16, f32)> {
    let Some(me) = view.me else { return Vec::new() };
    let here = in_town(view);
    (0..view.towns.len() as u16)
        .filter(|&t| view.map.gate_open(t) && Some(t) != here)
        .map(|t| (t, view.towns[usize::from(t)].distance(me.body.pos)))
        .collect()
}

/// The errand under way, in a line for the HUD.
pub fn errand_line(e: ErrandView) -> String {
    let to = e.to + 1;
    match e.kind {
        Errand::Escort => format!("Escort her to town {to} · {}%", e.state),
        Errand::Herd => format!("Herd the deer to town {to} · {} of {HERD}", e.state),
        Errand::Cargo => format!("Carry the cargo to town {to} · intact"),
    }
}

/// The next town along the road, its distance, and its bearing in radians.
pub fn next_town(view: &ViewState<'_>) -> Option<(u16, f32, f32)> {
    let me = view.me?;
    let reached = view.sheet.map_or(0, |s| s.saved_town);
    let n = usize::from(reached) + 1;
    let t = *view.towns.get(n)?;
    let d = t - me.body.pos;
    Some((n as u16, d.length(), game::geom::yaw_toward(d)))
}

/// What to do next, in a line under the place. None while you are down,
/// when the fallen screen says it.
pub fn objective(view: &ViewState<'_>) -> Option<String> {
    let me = view.me?;
    if me.downed() {
        return None;
    }
    if engaged(view).is_some() {
        return Some("Defeat the road guardian to open the gate.".into());
    }
    let (n, _, _) = next_town(view)?;
    let town = n + 1;
    let robe = view.sheet.is_some_and(|s| s.pack.items.iter().any(|i| i.base == Base::FlyingRobe));
    let short_of_cliff = view.map.route.valleys.get(&usize::from(n)).is_some_and(|v| v.place(me.body.pos).0 < v.rims().0);
    Some(if short_of_cliff && !robe {
        format!("The road to town {town} runs off a cliff. Take a flying robe from the rack at its edge.")
    } else if view.map.gate_open(n) {
        format!("Follow the road to town {town}.")
    } else {
        format!("Follow the road to town {town} and defeat the guardian at its gate.")
    })
}

/// A control the game shows until you have used it once.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Lesson {
    Move,
    Fight,
    Heal,
    Points,
}

/// How near a beast comes before the fight lesson shows.
const FIGHT_NEAR: f32 = 15.0;

impl Lesson {
    pub const ALL: [Lesson; 4] = [Lesson::Move, Lesson::Fight, Lesson::Heal, Lesson::Points];

    /// The keys to show, as caps.
    pub fn keys(self) -> &'static [&'static str] {
        match self {
            Lesson::Move => &["W", "A", "S", "D"],
            Lesson::Fight => &["Click", "1", "2", "3"],
            Lesson::Heal => &["Z"],
            Lesson::Points => &["I"],
        }
    }

    /// What the keys do.
    pub fn text(self) -> &'static str {
        match self {
            Lesson::Move => "move",
            Lesson::Fight => "attack and skills",
            Lesson::Heal => "drink a health potion",
            Lesson::Points => "spend your attribute points",
        }
    }

    /// Its name in storage.
    pub fn name(self) -> &'static str {
        match self {
            Lesson::Move => "move",
            Lesson::Fight => "fight",
            Lesson::Heal => "heal",
            Lesson::Points => "points",
        }
    }

    /// The lesson pressing the key with this `KeyboardEvent.code` learns.
    pub fn taught_by(code: &str) -> Option<Lesson> {
        Some(match code {
            "KeyW" | "KeyA" | "KeyS" | "KeyD" | "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight" => Lesson::Move,
            "Digit1" | "Digit2" | "Digit3" => Lesson::Fight,
            "KeyZ" => Lesson::Heal,
            "KeyI" | "KeyB" => Lesson::Points,
            _ => return None,
        })
    }
}

/// The one lesson to show now, if any: moving first, then whatever the
/// moment calls for, the most pressing first.
pub fn lesson(view: &ViewState<'_>, learned: &[Lesson]) -> Option<Lesson> {
    let me = view.me?;
    let sheet = view.sheet?;
    if me.downed() {
        return None;
    }
    let low = view.vitals.is_some_and(|v| v.hp * 5 < v.max_hp * 2);
    let beast_near = view
        .others
        .iter()
        .any(|a| matches!(a.look, Look::Beast(_)) && !a.downed() && a.body.pos.distance(me.body.pos) <= FIGHT_NEAR);
    let due = |l: Lesson| match l {
        Lesson::Move => true,
        Lesson::Heal => low && sheet.pack.potions(game::item::Potion::Health) > 0,
        Lesson::Fight => beast_near,
        Lesson::Points => sheet.points > 0,
    };
    [Lesson::Move, Lesson::Heal, Lesson::Fight, Lesson::Points]
        .into_iter()
        .find(|l| !learned.contains(l) && due(*l))
}

/// One line per stat an item gives.
pub fn item_lines(item: &Item) -> Vec<String> {
    item.stats()
        .iter()
        .map(|a| {
            let sign = if a.value >= 0 { "+" } else { "" };
            format!("{sign}{} {}", a.value, a.stat.name())
        })
        .collect()
}

/// A base as the anvil lists it: "Railgun (12 mat. + 4 Dark Crystal 玄晶)".
pub fn recipe_label(b: Base) -> String {
    let r = b.recipe();
    let extra: Vec<String> = r.extra.iter().map(|(m, n)| format!("{n} {}", m.name())).collect();
    if extra.is_empty() {
        format!("{} ({} mat.)", b.name(), r.bulk)
    } else {
        format!("{} ({} mat. + {})", b.name(), r.bulk, extra.join(", "))
    }
}

/// Every weapon in hand or backpack, where it is, for the anvil.
pub fn weapons(sheet: &game::Sheet) -> Vec<(ItemAt, Item)> {
    let worn = sheet.gear.get(Slot::MainHand).map(|i| (ItemAt::Worn(Slot::MainHand), i.clone()));
    let carried = sheet.pack.items.iter().enumerate().map(|(i, item)| (ItemAt::Pack(i as u8), item.clone()));
    worn.into_iter().chain(carried).filter(|(_, item)| item.base.is_weapon()).collect()
}

/// What one more plus does to its own stats: "Attack 34 → 38".
pub fn enhance_delta(item: &Item) -> String {
    let next = Item {
        plus: item.plus + 1,
        ..item.clone()
    };
    item.stats()
        .iter()
        .zip(next.stats())
        .filter(|(a, b)| a.value != b.value)
        .map(|(a, b)| format!("{} {} → {}", a.stat.name(), a.value, b.value))
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn item_title(item: &Item) -> String {
    format!("{} (lv {})", item.name(), item.level)
}

/// Whether `class` can wear `item`, and if not, why.
pub fn wearable(item: &Item, class: Class, level: u8) -> Result<(), String> {
    if item.base.slot().is_none() {
        return Err("carried, never worn".into());
    }
    if !item.base.usable_by(class) {
        return Err(format!("{}s can't use this", class.name()));
    }
    if !item.wearable_at(level) {
        return Err(format!("needs level {}", item.level));
    }
    Ok(())
}

/// Where an item of a base with `slot` goes: worn there, or carried.
pub fn slot_label(slot: Option<Slot>) -> &'static str {
    slot.map_or("Carried", Slot::name)
}

/// The derived stats as the character panel lists them.
pub fn stat_lines(d: &Derived) -> Vec<(String, String)> {
    vec![
        ("Health".into(), d.max_hp.to_string()),
        ("Blood".into(), d.max_blood.to_string()),
        ("Attack".into(), d.attack.to_string()),
        ("Defense".into(), d.defense.to_string()),
        ("Crit".into(), format!("{:.1}%", d.crit)),
        ("Dodge".into(), format!("{:.1}%", d.dodge)),
        ("Healing".into(), d.heal.to_string()),
        ("Speed".into(), format!("{:.0}%", d.speed * 100.0)),
        ("Haste".into(), format!("{:.0}%", d.haste * 100.0)),
    ]
}

/// A dot on the minimap.
#[derive(Clone, Debug, PartialEq)]
pub struct Blip {
    /// From the map's centre, in its units (the map is ±1 across).
    pub x: f32,
    pub y: f32,
    pub kind: BlipKind,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BlipKind {
    Me,
    Ally,
    Bot,
    Beast,
    Guardian,
    Town,
    Site,
    Loot,
}

/// Everything on the minimap: north up, `range` metres to each edge.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Minimap {
    pub blips: Vec<Blip>,
    /// Road pieces, as (x1, y1, x2, y2) in map units.
    pub roads: Vec<[f32; 4]>,
    /// Which way you face, radians clockwise from north.
    pub heading: f32,
}

pub const MAP_RANGE: f32 = 110.0;

pub fn minimap(view: &ViewState<'_>) -> Option<Minimap> {
    let me = view.me?;
    let c = me.body.pos;
    let to = |p: Vec2| ((p.x - c.x) / MAP_RANGE, -(p.y - c.y) / MAP_RANGE);
    let inside = |(x, y): (f32, f32)| x.abs() <= 1.0 && y.abs() <= 1.0;
    let mut m = Minimap {
        heading: me.body.yaw,
        ..Minimap::default()
    };
    let mut seen_roads = std::collections::BTreeSet::new();
    for k in ChunkKey::of(c).around(4) {
        let Some(ch) = view.map.get(k) else { continue };
        for r in &ch.roads {
            let key = (r.a.x.to_bits(), r.a.y.to_bits(), r.b.x.to_bits(), r.b.y.to_bits());
            if seen_roads.insert(key) {
                let (a, b) = (to(r.a), to(r.b));
                m.roads.push([a.0, a.1, b.0, b.1]);
            }
        }
        for s in &ch.sites {
            let p = to(s.pos);
            if inside(p) {
                m.blips.push(Blip {
                    x: p.0,
                    y: p.1,
                    kind: BlipKind::Site,
                });
            }
        }
    }
    for t in view.towns {
        let p = to(*t);
        if inside(p) {
            m.blips.push(Blip {
                x: p.0,
                y: p.1,
                kind: BlipKind::Town,
            });
        }
    }
    for l in view.loot {
        let p = to(l.pos);
        if inside(p) {
            m.blips.push(Blip {
                x: p.0,
                y: p.1,
                kind: BlipKind::Loot,
            });
        }
    }
    let party = view.party.map(|p| p.members.as_slice()).unwrap_or(&[]);
    for a in &view.others {
        let p = to(a.body.pos);
        let p = (p.0.clamp(-1.0, 1.0), p.1.clamp(-1.0, 1.0));
        let kind = match a.look {
            Look::Beast(s) if s.is_guardian() => BlipKind::Guardian,
            Look::Beast(_) => BlipKind::Beast,
            Look::Hero { .. } if party.contains(&a.id) || view.roster.iter().any(|m| m.id == a.id) => BlipKind::Ally,
            Look::Hero { .. } => BlipKind::Bot,
            Look::Turret => continue,
        };
        if kind == BlipKind::Beast && !inside(to(a.body.pos)) {
            continue;
        }
        m.blips.push(Blip { x: p.0, y: p.1, kind });
    }
    m.blips.push(Blip {
        x: 0.0,
        y: 0.0,
        kind: BlipKind::Me,
    });
    Some(m)
}

/// A floating number over an actor.
#[derive(Clone, Debug, PartialEq)]
pub struct Floater {
    pub actor: ActorId,
    pub text: String,
    pub class: &'static str,
    pub born_ms: f64,
    /// A little sideways scatter, so numbers do not stack.
    pub dx: f32,
}

/// Floating numbers for this tick's events.
pub fn floaters(view: &ViewState<'_>, events: &[game::Event], now_ms: f64) -> Vec<Floater> {
    let mut out = Vec::new();
    for (i, e) in events.iter().enumerate() {
        let dx = ((i * 37) % 9) as f32 * 6.0 - 24.0;
        let mine = |id: ActorId| view.me.is_some_and(|m| m.id == id);
        let (actor, text, class) = match *e {
            game::Event::Hit { target, amount, crit } => (
                target,
                if crit { format!("{amount}!") } else { amount.to_string() },
                if mine(target) {
                    "hurt"
                } else if crit {
                    "crit"
                } else {
                    "hit"
                },
            ),
            game::Event::Dodged { target } => (target, "dodge".into(), "miss"),
            game::Event::Healed { target, amount } => (target, format!("+{amount}"), "heal"),
            game::Event::LevelUp { who, level } => (who, format!("Level {level}!"), "level"),
            game::Event::Skill { who, skill } if !mine(who) => (who, skill.name().into(), "skill"),
            _ => continue,
        };
        out.push(Floater {
            actor,
            text,
            class,
            born_ms: now_ms,
            dx,
        });
    }
    out
}

/// The actor a floater rides on, wherever it is now.
pub fn floater_anchor(view: &ViewState<'_>, f: &Floater) -> Option<ActorState> {
    view.actor(f.actor).copied()
}

/// A moment worth stopping the eye for: a level, a town, a guardian.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Banner {
    pub title: String,
    pub sub: String,
    /// The banner's colour: "gold" or "jade".
    pub tone: &'static str,
}

/// The banner this tick's events call for, if any. Later events win.
pub fn banner(view: &ViewState<'_>, events: &[game::Event]) -> Option<Banner> {
    let mine = |id: ActorId| view.me.is_some_and(|m| m.id == id);
    let mut out = None;
    for e in events {
        let b = match *e {
            game::Event::Saved { who, town } if mine(who) => Banner {
                title: format!("Town {}", town + 1),
                sub: "You will return here if you fall.".into(),
                tone: "jade",
            },
            game::Event::Slain { town } => Banner {
                title: "Guardian slain".into(),
                sub: format!("The gates of town {} stand open.", town + 1),
                tone: "gold",
            },
            _ => continue,
        };
        out = Some(b);
    }
    out
}

/// Whether this tick's events hurt you.
pub fn hurt(view: &ViewState<'_>, events: &[game::Event]) -> bool {
    events
        .iter()
        .any(|e| matches!(*e, game::Event::Hit { target, .. } if view.me.is_some_and(|m| m.id == target)))
}

/// The nearest guardian in view: its health in percent and its level.
pub fn guardian(view: &ViewState<'_>) -> Option<(u8, u8)> {
    engaged(view).map(|a| (a.hp, a.level))
}

/// The guardian you are close enough to fight, if any.
fn engaged<'v>(view: &'v ViewState<'_>) -> Option<&'v ActorState> {
    let me = view.me?;
    view.others
        .iter()
        .filter(|a| matches!(a.look, Look::Beast(s) if s.is_guardian()) && !a.downed())
        .min_by(|a, b| {
            let da = a.body.pos.distance(me.body.pos);
            da.total_cmp(&b.body.pos.distance(me.body.pos))
        })
        .filter(|a| a.body.pos.distance(me.body.pos) < 45.0)
}

/// The game system speaking, after 系统 stories: a holographic panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemPanel {
    pub title: String,
    pub body: String,
}

/// An item this good is announced when it comes to you.
const SPECIAL: Grade = Grade::Superior;

/// What the system has to say, one panel at a time.
#[derive(Debug, Default)]
pub struct SystemVoice {
    queue: VecDeque<SystemPanel>,
    /// The special items you held last tick; none before your sheet
    /// arrives, so what you join holding goes unannounced.
    held: Option<Vec<Item>>,
    /// Guardians already announced.
    met: BTreeSet<ActorId>,
}

impl SystemVoice {
    /// Queues what this tick brings: a level, a special item new to your
    /// pack or gear, a guardian met for the first time.
    pub fn hear(&mut self, view: &ViewState<'_>, events: &[game::Event]) {
        let mine = |id: ActorId| view.me.is_some_and(|m| m.id == id);
        for e in events {
            if let game::Event::LevelUp { who, level } = *e
                && mine(who)
            {
                self.say(format!("Level {level} reached"), "Five attribute points granted. Press I.".into());
            }
        }
        if let Some(sheet) = view.sheet {
            let now = specials(sheet);
            for item in self.held.as_deref().map_or_else(Vec::new, |before| found(before, &now)) {
                self.say("检测到特殊信物".into(), format!("Special item detected: {}, level {}", item.name(), item.level));
            }
            self.held = Some(now);
        }
        if let Some(g) = engaged(view)
            && self.met.insert(g.id)
        {
            self.say(
                format!("Road guardian, level {}", g.level),
                "It bars the road. Defeat it to open the gates.".into(),
            );
        }
    }

    fn say(&mut self, title: String, body: String) {
        if self.queue.len() < 4 {
            self.queue.push_back(SystemPanel { title, body });
        }
    }

    /// The next panel to show.
    pub fn take(&mut self) -> Option<SystemPanel> {
        self.queue.pop_front()
    }
}

/// Every special item in `sheet`'s pack and gear.
fn specials(sheet: &Sheet) -> Vec<Item> {
    sheet
        .pack
        .items
        .iter()
        .chain(sheet.gear.iter().map(|(_, i)| i))
        .filter(|i| i.grade >= SPECIAL)
        .cloned()
        .collect()
}

/// The items in `now` beyond those in `before`, counting duplicates, so
/// moving one between pack and gear brings nothing new.
fn found(before: &[Item], now: &[Item]) -> Vec<Item> {
    let mut left: Vec<&Item> = before.iter().collect();
    now.iter()
        .filter(|i| match left.iter().position(|b| *b == *i) {
            Some(k) => {
                left.swap_remove(k);
                false
            }
            None => true,
        })
        .cloned()
        .collect()
}

/// The forge's three steps, after 锻刀武者: heat, hammer, quench.
pub const FORGE_STEPS: [(&str, &str); 3] = [
    ("三温 Heat", "Strike when the fire is at its truest heat."),
    ("锤法 Hammer", "Land the hammer on the heart of the blade."),
    ("三淬 Quench", "Plunge it as the colour turns."),
];

/// How long the marker takes to cross and come back, per step: each step
/// runs faster than the last.
const STRIKE_PERIOD_MS: [f64; 3] = [1500.0, 1150.0, 850.0];

/// Where the forge marker sits, 0 to 1, `ms` into step `step`.
pub fn strike_pos(step: usize, ms: f64) -> f64 {
    let period = STRIKE_PERIOD_MS[step.min(2)];
    let t = (ms / period).rem_euclid(1.0);
    if t < 0.5 { t * 2.0 } else { 2.0 - t * 2.0 }
}

/// How well a strike at `pos` landed, 0 to 100: the middle is perfect.
pub fn strike_score(pos: f64) -> u8 {
    ((1.0 - (pos - 0.5).abs() * 2.0) * 100.0).round().clamp(0.0, 100.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use game::item::{Base, Item};

    #[test]
    fn errand_lines_say_where_and_how_it_goes() {
        let line = |kind, state| errand_line(ErrandView { kind, to: 2, state });
        assert_eq!(line(Errand::Escort, 40), "Escort her to town 3 · 40%");
        assert_eq!(line(Errand::Herd, 3), "Herd the deer to town 3 · 3 of 3");
        assert_eq!(line(Errand::Cargo, 1), "Carry the cargo to town 3 · intact");
    }

    #[test]
    fn item_lines_show_base_stats_and_affixes() {
        let item = Item::plain(Base::Axe, 1);
        assert_eq!(item_lines(&item), vec!["+9 Attack".to_string()]);
        assert!(wearable(&item, Class::Fighter, 1).is_ok());
        assert!(wearable(&item, Class::Healer, 1).is_err());
        assert!(wearable(&Item::plain(Base::Ring, 20), Class::Healer, 1).is_err());
    }

    #[test]
    fn the_anvil_offers_held_and_carried_weapons_and_shows_the_next_plus() {
        let mut sheet = game::Sheet {
            class: Class::Mechanic,
            level: 1,
            xp: 0,
            xp_next: 1,
            points: 0,
            base: Class::Mechanic.base(),
            derived: Default::default(),
            gear: game::item::starter(Class::Mechanic),
            pack: Default::default(),
            saved_town: 0,
            undo: None,
            slots: 30,
        };
        sheet.pack.items.push(Item::plain(Base::Ring, 1));
        sheet.pack.items.push(Item::plain(Base::Railgun, 1));
        let at: Vec<ItemAt> = weapons(&sheet).into_iter().map(|(at, _)| at).collect();
        assert_eq!(at, vec![ItemAt::Worn(Slot::MainHand), ItemAt::Pack(1)]);
        assert_eq!(enhance_delta(&Item::plain(Base::Railgun, 1)), "Attack 14 → 16");
    }

    #[test]
    fn only_a_special_item_new_to_you_is_found() {
        let spirit = Item {
            grade: Grade::Spirit,
            ..Item::plain(Base::Sword, 5)
        };
        let one = std::slice::from_ref(&spirit);
        assert!(found(one, one).is_empty());
        assert_eq!(found(one, &[spirit.clone(), spirit.clone()]), one);
        assert_eq!(found(&[], one), one);
        assert!(found(one, &[]).is_empty());
    }

    #[test]
    fn a_waystone_reaches_every_other_open_town() {
        let mut map = game::world::Map::new(1);
        map.slain.extend([1, 3]);
        let towns = [Vec2::new(0.0, 0.0), Vec2::new(100.0, 0.0), Vec2::new(200.0, 0.0), Vec2::new(300.0, 0.0)];
        let opened = BTreeSet::new();
        let at = |x: f32| {
            let view = ViewState {
                you: ActorId(1),
                host: None,
                me: Some(crate::sound::tests::hero(1, x)),
                others: Vec::new(),
                flights: Vec::new(),
                loot: &[],
                map: &map,
                towns: &towns,
                roster: &[],
                party: None,
                sheet: None,
                vitals: None,
                opened: &opened,
            };
            destinations(&view)
        };
        assert_eq!(at(1.0), vec![(1, 99.0), (3, 299.0)]);
        assert_eq!(at(101.0), vec![(0, 101.0), (3, 199.0)]);
    }

    fn sheet(points: u16) -> game::Sheet {
        game::Sheet {
            class: Class::Fighter,
            level: 1,
            xp: 0,
            xp_next: 1,
            points,
            base: Class::Fighter.base(),
            derived: Default::default(),
            gear: game::item::starter(Class::Fighter),
            pack: Default::default(),
            saved_town: 0,
            undo: None,
            slots: 30,
        }
    }

    /// Runs `f` on a view of a straight road east, towns every 100 m, you
    /// at `x` among `others`.
    fn on_road<R>(
        x: f32,
        others: Vec<ActorState>,
        sheet: &game::Sheet,
        vitals: Option<game::Vitals>,
        map: impl FnOnce(&mut game::world::Map),
        f: impl FnOnce(&ViewState<'_>) -> R,
    ) -> R {
        let mut m = game::world::Map::new(1);
        m.route.valleys.clear();
        map(&mut m);
        let towns = [Vec2::new(0.0, 0.0), Vec2::new(100.0, 0.0), Vec2::new(200.0, 0.0)];
        let opened = BTreeSet::new();
        let view = ViewState {
            you: ActorId(1),
            host: None,
            me: Some(crate::sound::tests::hero(1, x)),
            others,
            flights: Vec::new(),
            loot: &[],
            map: &m,
            towns: &towns,
            roster: &[],
            party: None,
            sheet: Some(sheet),
            vitals,
            opened: &opened,
        };
        f(&view)
    }

    #[test]
    fn the_objective_follows_the_road_to_the_guardian_then_the_gate() {
        let s = sheet(0);
        let say = |x: f32, others: Vec<ActorState>, slain: bool| {
            on_road(
                x,
                others,
                &s,
                None,
                |m| {
                    if slain {
                        m.slain.insert(1);
                    }
                },
                objective,
            )
        };
        let guardian = crate::sound::tests::beast(2, game::beast::Species::Guardian, 70.0);
        assert_eq!(
            say(10.0, vec![], false).as_deref(),
            Some("Follow the road to town 2 and defeat the guardian at its gate.")
        );
        assert_eq!(say(60.0, vec![guardian], false).as_deref(), Some("Defeat the road guardian to open the gate."));
        assert_eq!(say(60.0, vec![], true).as_deref(), Some("Follow the road to town 2."));
    }

    #[test]
    fn the_objective_sends_you_for_a_robe_only_short_of_the_cliff_and_without_one() {
        let valley = |m: &mut game::world::Map| {
            m.route.valleys.insert(
                1,
                game::world::Valley {
                    center: Vec2::new(50.0, 0.0),
                    ahead: Vec2::new(1.0, 0.0),
                    from: -50.0,
                    to: 50.0,
                },
            );
        };
        let bare = sheet(0);
        let mut robed = sheet(0);
        robed.pack.items.push(Item::plain(Base::FlyingRobe, 1));
        let robe_line = "The road to town 2 runs off a cliff. Take a flying robe from the rack at its edge.";
        assert_eq!(on_road(5.0, vec![], &bare, None, valley, objective).as_deref(), Some(robe_line));
        assert_ne!(on_road(5.0, vec![], &robed, None, valley, objective).as_deref(), Some(robe_line));
        assert_ne!(on_road(60.0, vec![], &bare, None, valley, objective).as_deref(), Some(robe_line));
    }

    #[test]
    fn lessons_show_one_at_a_time_until_learned() {
        let s = sheet(5);
        let hurt = game::Vitals {
            hp: 30,
            max_hp: 100,
            ..Default::default()
        };
        let wolf = crate::sound::tests::beast(2, game::beast::Species::Wolf, 10.0);
        let show = |learned: &[Lesson], others: Vec<ActorState>, vitals| on_road(0.0, others, &s, vitals, |_| {}, |v| lesson(v, learned));
        assert_eq!(show(&[], vec![], None), Some(Lesson::Move));
        let moved = [Lesson::Move];
        assert_eq!(show(&moved, vec![wolf], Some(hurt)), Some(Lesson::Heal));
        assert_eq!(show(&moved, vec![wolf], None), Some(Lesson::Fight));
        assert_eq!(show(&moved, vec![], None), Some(Lesson::Points));
        assert_eq!(show(&Lesson::ALL, vec![wolf], Some(hurt)), None);
        assert_eq!(Lesson::taught_by("ArrowLeft"), Some(Lesson::Move));
        assert_eq!(Lesson::taught_by("KeyB"), Some(Lesson::Points));
        assert_eq!(Lesson::taught_by("KeyF"), None);
    }

    #[test]
    fn the_forge_marker_sweeps_and_the_middle_scores_best() {
        assert_eq!(strike_pos(0, 0.0), 0.0);
        assert!((strike_pos(0, 750.0) - 1.0).abs() < 1e-9);
        assert!((strike_pos(2, 425.0) - 1.0).abs() < 1e-9);
        assert_eq!(strike_score(0.5), 100);
        assert_eq!(strike_score(0.0), 0);
        assert_eq!(strike_score(1.0), 0);
        assert_eq!(strike_score(0.25), 50);
    }
}
