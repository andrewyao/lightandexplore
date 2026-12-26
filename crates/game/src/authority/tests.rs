use super::*;
use crate::actor::Kind;
use crate::beast::Species;
use crate::item::{Impact, Material, Potion};
use crate::replica::Replica;
use crate::wire::NewHero;

fn hello(name: &str, class: Class) -> Vec<u8> {
    wire::encode(&ClientMsg::Hello {
        name: name.into(),
        hero: NewHero { class, female: false },
        save: None,
        world: Some(WorldSave { seed: 77, reached: 0 }),
        resume: None,
    })
}

fn welcomed(step: &Step, conn: ConnId) -> ActorId {
    let first = step.send.iter().find(|(to, _)| *to == To::One(conn)).expect("a welcome");
    match wire::decode_server(first.1.as_bytes()) {
        Ok(ServerMsg::Welcome { you, .. }) => you,
        other => panic!("expected a welcome, got {other:?}"),
    }
}

fn join(room: &mut Room, conn: u64, name: &str, class: Class) -> ActorId {
    let step = room.join(ConnId(conn), &hello(name, class)).expect("joins");
    welcomed(&step, ConnId(conn))
}

fn ticks(room: &mut Room, n: u32) {
    for _ in 0..n {
        room.tick();
    }
}

fn act(room: &mut Room, conn: u64, a: Action) {
    room.frame(ConnId(conn), &wire::encode(&ClientMsg::Act(a))).expect("a valid action");
}

fn put_beast(room: &mut Room, species: Species, level: u8, at: Vec2) -> ActorId {
    let k = ChunkKey::of(at);
    room.spawn_beast(species, level, at, k, None)
}

#[test]
fn the_first_player_hosts_and_gets_the_world_around_them() {
    let mut room = Room::new(1);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    assert_eq!(room.host, Some(a));
    assert_eq!(room.map().seed, 77, "the host's saved world seeds the room");
    let mut chunks = 0;
    for _ in 0..40 {
        let step = room.tick();
        chunks += step
            .send
            .iter()
            .filter(|(_, f)| matches!(wire::decode_server(f.as_bytes()), Ok(ServerMsg::Chunk { .. })))
            .count();
    }
    let side = (2 * SEND_RINGS + 1) as usize;
    assert_eq!(chunks, side * side, "every chunk in reach, once");
    let b = join(&mut room, 2, "Bo", Class::Archer);
    assert_eq!(room.host, Some(a));
    assert_ne!(a, b);
}

#[test]
fn walking_far_keeps_the_room_and_its_beasts_bounded() {
    let mut room = Room::new(2);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    let dir = Vec2::new(0.6, 0.8);
    for i in 0..60 {
        room.place(a, dir * (i as f32 * CHUNK_STEP));
        if let Some(x) = room.actors.get_mut(&a) {
            x.hp = x.max_hp();
            x.status = Status::Alive;
        }
        ticks(&mut room, 3);
        let side = (2 * (SEND_RINGS + 3) + 1) as usize;
        assert!(room.map().len() <= side * side * 2, "{}", room.map().len());
        assert!(room.awake.len() <= 49, "{}", room.awake.len());
        assert!(room.actors.len() < 400, "{}", room.actors.len());
    }
}

const CHUNK_STEP: f32 = crate::world::CHUNK;

#[test]
fn a_fighter_kills_a_wolf_for_experience_and_loot() {
    let mut room = Room::new(3);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    // Away from town, so no one else steals the kill.
    room.tick();
    room.place(a, Vec2::new(200.0, 200.0));
    room.tick();
    let pos = room.actors[&a].body.pos;
    let wolf = put_beast(&mut room, Species::Wolf, 1, pos + Vec2::new(0.0, 1.5));
    let yaw = crate::geom::yaw_toward(room.actors[&wolf].body.pos - pos);
    let mut t = 0;
    while room.actors.contains_key(&wolf) && t < 200 {
        let input = Input {
            tick: Tick(t + 1),
            yaw,
            attack: true,
            ..Input::default()
        };
        room.frame(ConnId(1), &wire::encode(&ClientMsg::Input(input))).expect("input");
        room.tick();
        t += 1;
    }
    assert!(!room.actors.contains_key(&wolf), "the wolf fell");
    let h = room.actors[&a].hero().expect("hero");
    assert!(h.xp > 0 || h.level > 1);
}

#[test]
fn a_downed_hero_goes_back_to_its_saved_town_poorer() {
    let mut room = Room::new(4);
    let a = join(&mut room, 1, "Ann", Class::Archer);
    room.tick();
    let far = Vec2::new(200.0, 200.0);
    room.place(a, far);
    let gold = room.actors[&a].hero().expect("hero").pack.gold;
    let s = crate::actor::Striker {
        by: ActorId(999),
        attack: 100_000,
        crit: 0.0,
        hero: false,
        venom: 0.0,
    };
    room.strike(s, a, 1.0);
    assert!(!room.actors[&a].alive());
    ticks(&mut room, DOWNED_TICKS + 2);
    let x = &room.actors[&a];
    assert!(x.alive());
    assert!(x.body.pos.distance(room.map().route.towns[0]) < 8.0);
    assert_eq!(x.hero().expect("hero").pack.gold, gold - gold / 10);
}

#[test]
fn a_revive_potion_brings_back_an_ally() {
    let mut room = Room::new(5);
    let a = join(&mut room, 1, "Ann", Class::Healer);
    let b = join(&mut room, 2, "Bo", Class::Fighter);
    let pa = room.actors[&a].body.pos;
    room.place(b, pa + Vec2::new(1.0, 0.0));
    room.actors.get_mut(&b).expect("b").status = Status::Downed { until: room.now + 100 };
    room.actors.get_mut(&b).expect("b").hp = 0;
    act(&mut room, 1, Action::Drink(Potion::Revive));
    assert!(room.actors[&b].alive());
    assert_eq!(room.actors[&a].hero().expect("hero").pack.potions(Potion::Revive), 0);
}

#[test]
fn the_guardian_keeps_town_two_shut_until_it_falls() {
    let mut room = Room::new(6);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    let lair = room.map().route.lair(1).expect("lair");
    let town = room.map().route.towns[1];
    room.place(a, lair + Vec2::new(3.0, 3.0));
    ticks(&mut room, 2);
    let guardian = room
        .actors
        .values()
        .find(|x| x.beast().is_some_and(|b| b.guards == Some(1)))
        .map(|x| x.id)
        .expect("the guardian woke");
    // Standing at the town's centre does not save while its gate is shut.
    room.place(a, town);
    ticks(&mut room, 2);
    assert_eq!(room.actors[&a].hero().expect("hero").saved_town, 0);
    let s = room.actors[&a].striker(room.now);
    room.actors.get_mut(&guardian).expect("g").hp = 1;
    room.strike(crate::actor::Striker { attack: 10_000, ..s }, guardian, 1.0);
    assert!(room.map().slain.contains(&1));
    ticks(&mut room, 2);
    assert_eq!(room.actors[&a].hero().expect("hero").saved_town, 1);
}

fn ask(to: ActorId) -> Action {
    Action::Ask { to, way: Way::Teleport }
}

#[test]
fn joining_a_party_needs_its_leaders_yes() {
    let mut room = Room::new(7);
    let host = join(&mut room, 1, "Ann", Class::Fighter);
    let b = join(&mut room, 2, "Bo", Class::Archer);
    let c = join(&mut room, 3, "Cy", Class::Mechanic);
    let d = join(&mut room, 4, "Di", Class::Healer);
    assert_eq!(room.party_of(b), Some(b), "everyone starts alone");
    // Any player leads their own party; the host has no say in it.
    act(&mut room, 3, ask(b));
    act(&mut room, 1, Action::Decide { who: c, accept: true });
    assert_eq!(room.party_of(c), Some(c));
    act(&mut room, 2, Action::Decide { who: c, accept: true });
    assert_eq!(room.party_of(c), Some(b));
    // Asking for a member asks its leader, and only the leader decides.
    act(&mut room, 4, ask(c));
    act(&mut room, 3, Action::Decide { who: d, accept: true });
    assert_eq!(room.party_of(d), Some(d));
    act(&mut room, 2, Action::Decide { who: d, accept: false });
    assert_eq!(room.party_of(d), Some(d));
    // A decision twice does nothing.
    act(&mut room, 2, Action::Decide { who: d, accept: true });
    assert_eq!(room.party_of(d), Some(d));
    // A member can't kick; the leader can.
    act(&mut room, 4, ask(b));
    act(&mut room, 2, Action::Decide { who: d, accept: true });
    act(&mut room, 3, Action::Kick(d));
    assert_eq!(room.party_of(d), Some(b));
    act(&mut room, 2, Action::Kick(c));
    assert_eq!(room.party_of(c), Some(c));
    assert_eq!(room.party_of(host), Some(host));
}

#[test]
fn the_host_leaving_hands_the_room_on_and_breaks_up_the_party() {
    let mut room = Room::new(8);
    let host = join(&mut room, 1, "Ann", Class::Fighter);
    let b = join(&mut room, 2, "Bo", Class::Archer);
    act(&mut room, 2, ask(host));
    act(&mut room, 1, Action::Decide { who: b, accept: true });
    room.frame(ConnId(1), &wire::encode(&ClientMsg::Leave)).expect("leave");
    assert!(!room.actors.contains_key(&host));
    assert_eq!(room.host, Some(b));
    assert_eq!(room.party_of(b), Some(b));
}

#[test]
fn a_dropped_player_keeps_their_hero_through_the_grace_and_resumes() {
    let mut room = Room::new(9);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    room.leave(ConnId(1));
    ticks(&mut room, GRACE_TICKS - 1);
    assert!(room.actors.contains_key(&a));
    let again = wire::encode(&ClientMsg::Hello {
        name: "Ann".into(),
        hero: NewHero {
            class: Class::Fighter,
            female: false,
        },
        save: None,
        world: None,
        resume: Some(a),
    });
    let step = room.join(ConnId(5), &again).expect("resumes");
    assert_eq!(welcomed(&step, ConnId(5)), a);
    room.leave(ConnId(5));
    ticks(&mut room, GRACE_TICKS + 1);
    assert!(!room.actors.contains_key(&a));
    assert!(room.is_empty());
}

#[test]
fn a_bot_hero_joins_for_its_fee_and_follows() {
    let mut room = Room::new(10);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    ticks(&mut room, 2);
    let bot = room
        .actors
        .values()
        .find(|x| x.hero().is_some_and(|h| !h.human && h.owner.is_none()))
        .map(|x| x.id)
        .expect("town 1's tavern has bots");
    let fee = recruit_fee(room.actors[&bot].level(), 1);
    let bp = room.actors[&bot].body.pos;
    room.place(a, bp + Vec2::new(1.0, 0.0));
    room.with_hero(a, |h| h.pack.gold = fee + 5);
    act(&mut room, 1, Action::Recruit(bot));
    assert_eq!(room.actors[&bot].hero().expect("bot").owner, Some(a));
    assert_eq!(room.actors[&a].hero().expect("a").pack.gold, 5);
    assert_eq!(room.party_heroes(a), vec![a, bot]);
    // Walk away; the companion follows.
    room.place(a, bp + Vec2::new(20.0, 0.0));
    ticks(&mut room, 100);
    assert!(room.actors[&bot].body.pos.distance(room.actors[&a].body.pos) < 6.0);
    // It is in the next save.
    let save = room.save_of(a).expect("save");
    assert_eq!(save.companions.len(), 1);
}

fn town_helpers(room: &Room, town: u16) -> Vec<u8> {
    room.actors
        .values()
        .filter(|x| x.hero().is_some_and(|h| !h.human && h.owner.is_none()))
        .filter(|x| room.map().route.town_at(x.body.pos) == Some(town))
        .map(Actor::level)
        .collect()
}

#[test]
fn a_seasoned_hero_finds_town_helpers_near_its_level() {
    let mut room = Room::new(10);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    room.with_hero(a, |h| h.level = 12);
    ticks(&mut room, 2);
    let levels = town_helpers(&room, 0);
    assert_eq!(levels.len(), 3);
    assert!(levels.iter().all(|l| (11..=12).contains(l)), "{levels:?}");
}

#[test]
fn a_new_hero_finds_level_one_helpers_even_deep_down_the_road() {
    let mut room = Room::new(10);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    let town = room.map().route.towns[2];
    room.place(a, town);
    ticks(&mut room, 2);
    let levels = town_helpers(&room, 2);
    assert_eq!(levels.len(), 3);
    assert!(levels.iter().all(|&l| l == 1), "{levels:?}");
}

#[test]
fn a_wanderer_keeps_the_level_of_the_wild() {
    let mut room = Room::new(10);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    room.with_hero(a, |h| h.level = 30);
    let (at, level) = {
        let map = room.map.as_mut().expect("map");
        let mut found = None;
        'outer: for r in 0..60 {
            for k in ChunkKey::new(0, 0).around(r).into_iter().filter(|k| k.ring(ChunkKey::new(0, 0)) == r as u32) {
                for s in map.ensure(k).spawns.clone() {
                    if let crate::world::Spawn::Hero { level, at, .. } = s
                        && map.route.town_at(at).is_none()
                    {
                        found = Some((at, level));
                        break 'outer;
                    }
                }
            }
        }
        found.expect("a wanderer somewhere near")
    };
    room.place(a, at + Vec2::new(30.0, 0.0));
    ticks(&mut room, 2);
    let wanderer = room
        .actors
        .values()
        .filter(|x| x.hero().is_some_and(|h| !h.human && h.owner.is_none()))
        .min_by(|x, y| x.body.pos.distance(at).total_cmp(&y.body.pos.distance(at)))
        .expect("the wanderer wakes");
    assert!(wanderer.body.pos.distance(at) < 2.0);
    assert_eq!(wanderer.level(), level);
}

#[test]
fn a_tampered_save_starts_a_new_hero() {
    let mut room = Room::new(11);
    let mut save = CharacterSave::new(Class::Archer, true);
    save.base.dex = 9000;
    let bytes = wire::encode(&ClientMsg::Hello {
        name: "Cheat".into(),
        hero: NewHero {
            class: Class::Healer,
            female: false,
        },
        save: Some(save),
        world: None,
        resume: None,
    });
    let step = room.join(ConnId(1), &bytes).expect("joins");
    let id = welcomed(&step, ConnId(1));
    let h = room.actors[&id].hero().expect("hero");
    assert_eq!(h.class, Class::Healer);
    assert_eq!(h.level, 1);
}

#[test]
fn a_ninth_player_is_turned_away() {
    let mut room = Room::new(12);
    for i in 0..MAX_PLAYERS as u64 {
        join(&mut room, i + 1, "P", Class::Fighter);
    }
    let step = room.join(ConnId(99), &hello("Late", Class::Fighter)).expect("answers");
    assert!(step.close.contains(&ConnId(99)));
    let first = step.send.iter().find(|(to, _)| *to == To::One(ConnId(99))).map(|(_, f)| f.as_bytes());
    assert_eq!(first.and_then(crate::rooms::turned_away), Some(crate::rooms::TurnedAway::RoomFull));
}

/// The prop of a kind `want` takes nearest the origin, by chunk rings.
fn nearest_prop(room: &mut Room, want: impl Fn(PropKind) -> bool) -> (ChunkKey, u16, Vec2) {
    let map = room.map.as_mut().expect("map");
    for r in 0..60 {
        for k in ChunkKey::new(0, 0).around(r).into_iter().filter(|k| k.ring(ChunkKey::new(0, 0)) == r as u32) {
            let c = map.ensure(k);
            if let Some((i, p)) = c.props.iter().enumerate().find(|(_, p)| want(p.kind)) {
                return (k, i as u16, p.pos);
            }
        }
    }
    panic!("no such prop near")
}

#[test]
fn walking_into_a_chest_opens_it() {
    let mut room = Room::new(13);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    let (key, index, pos) = nearest_prop(&mut room, |k| k == PropKind::Chest);
    room.place(a, pos + Vec2::new(4.0, 0.0));
    ticks(&mut room, 1);
    assert!(!room.opened.contains_key(&(key, index)), "out of reach");
    room.place(a, pos + Vec2::new(1.0, 0.0));
    ticks(&mut room, 1);
    assert!(room.opened.contains_key(&(key, index)));
    assert!(room.loot.values().any(|l| l.pos.distance(pos) < 2.0), "its goods spill out");
}

#[test]
fn a_mechanic_walking_into_ore_gathers_it() {
    let mut room = Room::new(13);
    let a = join(&mut room, 1, "Ann", Class::Mechanic);
    let (key, index, pos) = nearest_prop(&mut room, |k| matches!(k, PropKind::Ore(_)));
    room.place(a, pos + Vec2::new(1.0, 0.0));
    ticks(&mut room, 1);
    assert!(room.opened.contains_key(&(key, index)));
    assert!(room.actors[&a].hero().expect("hero").pack.materials.values().any(|n| *n > 0));
}

#[test]
fn a_mechanic_gathers_ore_but_a_fighter_cannot() {
    let mut room = Room::new(13);
    let a = join(&mut room, 1, "Ann", Class::Mechanic);
    let b = join(&mut room, 2, "Bo", Class::Fighter);
    let (key, index, pos) = nearest_prop(&mut room, |k| matches!(k, PropKind::Ore(_)));
    for who in [a, b] {
        room.place(who, pos + Vec2::new(1.0, 0.0));
    }
    act(&mut room, 2, Action::Use { chunk: key, prop: index });
    let total = |room: &Room, who: ActorId| -> u32 { room.actors[&who].hero().expect("hero").pack.materials.values().map(|n| u32::from(*n)).sum() };
    assert_eq!(total(&room, b), 0);
    act(&mut room, 1, Action::Use { chunk: key, prop: index });
    assert!(total(&room, a) > 0);
}

#[test]
fn a_mechanic_forges_in_town_from_materials() {
    let mut room = Room::new(14);
    let a = join(&mut room, 1, "Ann", Class::Mechanic);
    room.with_hero(a, |h| h.pack.add_material(crate::item::Material::CloudIron, 4));
    act(
        &mut room,
        1,
        Action::Forge {
            base: Base::Blade,
            material: crate::item::Material::CloudIron,
            timing: [90, 95, 100],
        },
    );
    let h = room.actors[&a].hero().expect("hero");
    assert_eq!(h.pack.items.len(), 1);
    assert_eq!(h.pack.material(crate::item::Material::CloudIron), 0);
    assert!(h.pack.items[0].plausible());
}

fn total_materials(room: &Room, who: ActorId) -> u32 {
    room.actors[&who].hero().expect("hero").pack.materials.values().map(|n| u32::from(*n)).sum()
}

fn give_railgun_materials(room: &mut Room, who: ActorId) {
    room.with_hero(who, |h| {
        h.pack.add_material(Material::CloudIron, 12);
        h.pack.add_material(Material::DarkCrystal, 4);
        h.pack.add_material(Material::ColdCopper, 6);
    });
}

fn forge_railgun(room: &mut Room, conn: u64) {
    act(
        room,
        conn,
        Action::Forge {
            base: Base::Railgun,
            material: Material::CloudIron,
            timing: [80, 80, 80],
        },
    );
}

#[test]
fn a_mechanic_forges_a_railgun_from_its_whole_recipe_and_not_without() {
    let mut room = Room::new(15);
    let a = join(&mut room, 1, "Ann", Class::Mechanic);
    room.with_hero(a, |h| {
        h.pack.add_material(Material::CloudIron, 12);
        h.pack.add_material(Material::ColdCopper, 6);
    });
    forge_railgun(&mut room, 1);
    assert!(room.actors[&a].hero().expect("hero").pack.items.is_empty(), "no dark crystal, no railgun");
    assert_eq!(total_materials(&room, a), 18, "a refused forge takes nothing");

    room.with_hero(a, |h| h.pack.add_material(Material::DarkCrystal, 4));
    forge_railgun(&mut room, 1);
    let h = room.actors[&a].hero().expect("hero");
    assert_eq!(h.pack.items.len(), 1);
    assert_eq!(h.pack.items[0].base, Base::Railgun);
    assert!(h.pack.items[0].plausible());
    assert_eq!(total_materials(&room, a), 0, "the whole recipe is spent");
}

#[test]
fn a_fighter_cannot_forge_a_railgun_even_with_the_materials() {
    let mut room = Room::new(16);
    let b = join(&mut room, 1, "Bo", Class::Fighter);
    give_railgun_materials(&mut room, b);
    forge_railgun(&mut room, 1);
    assert!(room.actors[&b].hero().expect("hero").pack.items.is_empty());
    assert_eq!(total_materials(&room, b), 22);
}

/// A mechanic out in the wild holding `weapon`, with stags at `offsets`
/// from it, all facing along +X. Returns the stags.
fn range_test(seed: u64, weapon: Base, offsets: &[Vec2]) -> (Room, Vec<ActorId>) {
    let mut room = Room::new(seed);
    let a = join(&mut room, 1, "Ann", Class::Mechanic);
    let at = Vec2::new(200.0, 200.0);
    room.place(a, at);
    room.with_hero(a, |h| {
        h.gear.put(Slot::MainHand, Item::plain(weapon, 1));
        h.refresh();
    });
    let stags = offsets
        .iter()
        .map(|o| {
            let s = put_beast(&mut room, Species::Stag, 30, at + *o);
            room.place(s, at + *o);
            // Still until shot, so where a stag wanders cannot decide a hit.
            if let Some(Kind::Beast(b)) = room.actors.get_mut(&s).map(|a| &mut a.kind) {
                b.wander_at = u32::MAX;
            }
            s
        })
        .collect();
    (room, stags)
}

/// Fires one shot along +X and lets it land. The stags that were hurt.
fn fire_once(room: &mut Room, stags: &[ActorId]) -> usize {
    let full: Vec<u32> = stags.iter().map(|s| room.actors[s].max_hp()).collect();
    let yaw = crate::geom::yaw_toward(Vec2::new(1.0, 0.0));
    for t in 0..40 {
        let input = Input {
            tick: Tick(t + 1),
            yaw,
            attack: t == 0,
            ..Input::default()
        };
        room.frame(ConnId(1), &wire::encode(&ClientMsg::Input(input))).expect("input");
        room.tick();
    }
    stags.iter().zip(full).filter(|(s, hp)| room.actors.get(s).is_none_or(|a| a.hp < *hp)).count()
}

#[test]
fn a_railgun_slug_pierces_every_beast_in_its_line_and_a_gun_stops_at_the_first() {
    let line = [Vec2::new(5.0, 0.0), Vec2::new(10.0, 0.0)];
    let (mut room, stags) = range_test(17, Base::Railgun, &line);
    assert_eq!(fire_once(&mut room, &stags), 2);
    let (mut room, stags) = range_test(17, Base::Gun, &line);
    assert_eq!(fire_once(&mut room, &stags), 1);
}

#[test]
fn a_rocket_bursts_over_a_cluster_of_beasts() {
    let cluster = [Vec2::new(8.0, 0.0), Vec2::new(9.0, 1.5), Vec2::new(9.0, -1.5)];
    let (mut room, stags) = range_test(18, Base::RocketLauncher, &cluster);
    assert_eq!(fire_once(&mut room, &stags), 3);
}

/// How many of `n` perfectly struck black-iron blades come out divine.
fn divine_forges(room: &mut Room, who: ActorId, n: usize) -> usize {
    let mut divine = 0;
    for _ in 0..n {
        room.with_hero(who, |h| {
            h.pack.items.clear();
            h.pack.add_material(Material::BlackIron, 4);
        });
        act(
            room,
            1,
            Action::Forge {
                base: Base::Blade,
                material: Material::BlackIron,
                timing: [100, 100, 100],
            },
        );
        let h = room.actors[&who].hero().expect("hero");
        divine += usize::from(h.pack.items[0].grade == crate::item::Grade::Divine);
    }
    divine
}

#[test]
fn only_a_deft_and_spirited_mechanic_forges_divine_work() {
    let mut room = Room::new(19);
    let a = join(&mut room, 1, "Ann", Class::Mechanic);
    assert_eq!(divine_forges(&mut room, a, 400), 0, "a green smith's perfect strikes are not enough");
    room.with_hero(a, |h| {
        h.base.dex = 60;
        h.base.spi = 60;
        h.refresh();
    });
    assert!(divine_forges(&mut room, a, 400) > 40);
}

#[test]
fn beasts_and_chests_never_drop_divine_work() {
    let mut room = Room::new(20);
    for _ in 0..20_000 {
        if let Goods::Item(i) = room.random_item(40, 1.0) {
            assert_ne!(i.grade, crate::item::Grade::Divine);
        }
    }
}

fn enhance_worn(room: &mut Room, conn: u64) {
    act(room, conn, Action::Enhance(crate::item::ItemAt::Worn(Slot::MainHand)));
}

fn attack_of(room: &Room, who: ActorId) -> u32 {
    room.actors[&who].hero().expect("hero").derived.attack
}

#[test]
fn enhancing_raises_attack_and_spends_its_cost() {
    let mut room = Room::new(21);
    let a = join(&mut room, 1, "Ann", Class::Mechanic);
    room.with_hero(a, |h| {
        h.pack.add_material(Material::PigIron, 10);
        h.pack.gold = 500;
    });
    let before = attack_of(&room, a);
    enhance_worn(&mut room, 1);
    let h = room.actors[&a].hero().expect("hero");
    let wrench = h.gear.get(Slot::MainHand).expect("wrench");
    assert_eq!(wrench.plus, 1);
    assert!(wrench.name().starts_with("+1 "));
    assert_eq!(h.pack.material(Material::PigIron), 7);
    assert_eq!(h.pack.gold, 450);
    assert!(attack_of(&room, a) > before);

    room.with_hero(a, |h| {
        h.pack.items.push(Item::plain(Base::Railgun, 1));
    });
    act(&mut room, 1, Action::Enhance(crate::item::ItemAt::Pack(0)));
    let h = room.actors[&a].hero().expect("hero");
    assert_eq!(h.pack.items[0].plus, 1, "a weapon in the backpack enhances too");
}

#[test]
fn a_non_mechanic_cannot_enhance() {
    let mut room = Room::new(22);
    let b = join(&mut room, 1, "Bo", Class::Fighter);
    room.with_hero(b, |h| {
        h.pack.add_material(Material::PigIron, 10);
        h.pack.gold = 500;
    });
    enhance_worn(&mut room, 1);
    let h = room.actors[&b].hero().expect("hero");
    assert_eq!(h.gear.get(Slot::MainHand).expect("sword").plus, 0);
    assert_eq!(h.pack.gold, 500);
}

#[test]
fn past_plus_five_takes_rare_ore_and_plus_ten_is_the_cap() {
    let mut room = Room::new(23);
    let a = join(&mut room, 1, "Ann", Class::Mechanic);
    let common = [Material::PigIron, Material::CloudIron, Material::ColdCopper, Material::RedCopper];
    room.with_hero(a, |h| {
        h.gear.get_mut(Slot::MainHand).expect("wrench").plus = 5;
        for m in common {
            h.pack.add_material(m, 999);
        }
        h.pack.gold = 1_000_000;
    });
    enhance_worn(&mut room, 1);
    let plus = |room: &Room| room.actors[&a].hero().expect("hero").gear.get(Slot::MainHand).expect("wrench").plus;
    assert_eq!(plus(&room), 5, "common ore cannot lift it to +6");

    room.with_hero(a, |h| {
        h.pack.add_material(Material::BlackIron, 999);
        h.pack.add_material(Material::DarkCrystal, 999);
    });
    for _ in 0..5 {
        enhance_worn(&mut room, 1);
    }
    assert_eq!(plus(&room), 10);
    let gold = room.actors[&a].hero().expect("hero").pack.gold;
    let attack = attack_of(&room, a);
    enhance_worn(&mut room, 1);
    assert_eq!(plus(&room), 10, "+10 is the cap");
    assert_eq!(room.actors[&a].hero().expect("hero").pack.gold, gold, "a refused enhancement is free");
    assert_eq!(attack_of(&room, a), attack);
    let worn = room.actors[&a].hero().expect("hero").gear.get(Slot::MainHand).expect("wrench").clone();
    assert!(worn.plausible());
    match room.actors[&a].look() {
        crate::model::Look::Hero { weapon_glow, .. } => assert_eq!(weapon_glow, 5),
        other => panic!("{other:?}"),
    }
}

/// The top of a drop of more than 6 m within one height step, nearest
/// the first town, and the way down it.
fn find_cliff(map: &Map) -> (Vec2, Vec2) {
    use crate::world::{HEIGHT_STEP, height_at};
    let h = |p: Vec2| height_at(map.seed, &map.route, p);
    let downs = [Vec2::new(1.0, 0.0), Vec2::new(-1.0, 0.0), Vec2::new(0.0, 1.0), Vec2::new(0.0, -1.0)];
    for r in 1..2000 {
        for i in -r..r {
            for (x, z) in [(i, -r), (r, i), (-i, r), (-r, -i)] {
                let p = Vec2::new(x as f32, z as f32) * (2.0 * HEIGHT_STEP);
                for d in downs {
                    if h(p) - h(p + d * HEIGHT_STEP) > 6.0 {
                        return (p, d);
                    }
                }
            }
        }
    }
    panic!("no cliff in the world");
}

/// The room and a replica of it, one tick at a time.
struct Mirror {
    room: Room,
    replica: Replica,
    now: f64,
    /// Inputs the replica numbered so far.
    numbered: u32,
}

impl Mirror {
    fn new(seed: u64) -> Mirror {
        Mirror::as_a(seed, Class::Archer)
    }

    fn as_a(seed: u64, class: Class) -> Mirror {
        let mut room = Room::new(seed);
        let step = room.join(ConnId(1), &hello("Ann", class)).expect("joins");
        let mut frames: Vec<Vec<u8>> = step
            .send
            .iter()
            .filter(|(to, _)| *to == To::One(ConnId(1)) || *to == To::All)
            .map(|(_, f)| f.as_bytes().to_vec())
            .collect();
        let mut replica = Replica::new(&frames.remove(0)).expect("welcome");
        for f in frames {
            replica.receive(&f, 0.0).expect("frame");
        }
        Mirror {
            room,
            replica,
            now: 0.0,
            numbered: 0,
        }
    }

    fn deliver(&mut self) {
        self.now += 50.0;
        let step = self.room.tick();
        for (to, f) in step.send {
            if to == To::One(ConnId(1)) || to == To::All {
                self.replica.receive(f.as_bytes(), self.now).expect("frame");
            }
        }
    }

    /// Settles, then walks `n` ticks along `yaw` turning by `turn` and
    /// jumping when `jump` says. Each frame reaches the room `LAG` ticks
    /// after the replica sent it, and on every tick the room takes an
    /// input its hero must stand where the replica predicted for it.
    /// Returns the lowest and highest the room's hero stood, and the
    /// fastest it rose or fell.
    fn walk(&mut self, yaw: f32, turn: f32, n: u32, jump: impl Fn(u32) -> bool) -> (f32, f32, f32) {
        const LAG: u32 = 3;
        for _ in 0..40 {
            self.deliver();
        }
        let you = self.replica.you();
        let (mut low, mut high, mut fastest) = (f32::INFINITY, f32::NEG_INFINITY, 0.0f32);
        let mut predicted = BTreeMap::new();
        let mut flying = VecDeque::new();
        let mut acked = self.room.humans[&you].ack;
        let mut checked = 0;
        for i in 0..n + LAG + INPUT_BUNDLE as u32 {
            if i < n {
                let yaw = yaw + turn * i as f32;
                let f = self.replica.input(Vec2::new(1.0, 0.0), yaw, false, 0, jump(i));
                self.numbered += 1;
                predicted.insert(Tick(self.numbered), self.replica.view(self.now).me.expect("me").body);
                if let Some(f) = f {
                    flying.push_back((i + LAG, f));
                }
            }
            while flying.front().is_some_and(|(due, _)| *due <= i) {
                let (_, f) = flying.pop_front().expect("in flight");
                self.room.frame(ConnId(1), f.as_bytes()).expect("input");
            }
            self.deliver();
            let server = self.room.actors[&you].body;
            let ack = self.room.humans[&you].ack;
            if ack != acked
                && let Some(me) = predicted.get(&ack)
            {
                assert!(
                    me.pos.distance(server.pos) < 1e-4 && (me.z - server.z).abs() < 1e-4,
                    "input {ack:?}: predicted {me:?} vs room {server:?}"
                );
                checked += 1;
            }
            acked = ack;
            low = low.min(server.z);
            high = high.max(server.z);
            fastest = fastest.max(server.vz.abs());
        }
        assert!(checked + INPUT_BUNDLE as u32 > n, "checked {checked} of {n}");
        (low, high, fastest)
    }
}

#[test]
fn the_replica_predicts_the_rooms_walk_climb_jump_and_fall_exactly() {
    let mut m = Mirror::new(15);
    m.walk(0.0, 0.05, 60, |_| false);

    let (top, down) = find_cliff(m.room.map());
    let you = m.replica.you();
    let up = crate::geom::yaw_toward(-down);
    m.room.place(you, top + down * 8.0);
    let (low, high, _) = m.walk(up, 0.0, 80, |_| false);
    assert!(high - low > 2.0, "climbed from {low} to {high}");

    let (_, _, fastest) = m.walk(up, 0.0, 40, |i| i % 15 == 0);
    assert!(fastest > 5.0, "jumped");

    m.room.place(you, top - down * 3.0);
    let (low, high, fastest) = m.walk(crate::geom::yaw_toward(down), 0.0, 60, |_| false);
    assert!(high - low > 6.0 && fastest > 8.0, "fell from {high} to {low} at {fastest}");
}

#[test]
fn a_replica_at_rest_sends_nothing_and_the_room_agrees_where_it_stands() {
    let mut m = Mirror::new(15);
    let you = m.replica.you();
    for _ in 0..40 {
        m.deliver();
    }
    let frames = |m: &mut Mirror, ticks: u32, mv: Vec2, attack: bool| {
        let mut sent = 0;
        for _ in 0..ticks {
            if let Some(f) = m.replica.input(mv, 1.0, attack, 0, false) {
                m.room.frame(ConnId(1), f.as_bytes()).expect("input");
                sent += 1;
            }
            m.deliver();
        }
        sent
    };
    assert_eq!(frames(&mut m, 2, Vec2::ZERO, false), 1, "the first input goes");
    assert_eq!(frames(&mut m, 100, Vec2::ZERO, false), 0, "standing still");
    assert_eq!(frames(&mut m, 100, Vec2::ZERO, true), 1, "only the press of attack");
    let me = m.replica.view(m.now).me.expect("me").body;
    assert_eq!(m.room.actors[&you].body, me);
    assert_eq!(frames(&mut m, 9, Vec2::new(1.0, 0.0), true), 3, "walking, a frame per bundle");
}

#[test]
fn a_hero_falling_with_hands_off_still_sends_and_a_backlogged_room_agrees() {
    let mut m = Mirror::new(15);
    let you = m.replica.you();
    for _ in 0..40 {
        m.deliver();
    }
    m.room.actors.get_mut(&you).expect("hero").body.z += 20.0;
    m.deliver();
    let mut frames = Vec::new();
    for i in 0..6 {
        let mv = if (2..5).contains(&i) { Vec2::ZERO } else { Vec2::new(1.0, 0.0) };
        frames.extend(m.replica.input(mv, 0.0, false, 0, false));
    }
    let me = m.replica.view(m.now).me.expect("me").body;
    for f in &frames {
        m.room.frame(ConnId(1), f.as_bytes()).expect("input");
    }
    for _ in 0..6 {
        m.room.tick();
    }
    assert_eq!(m.room.humans[&you].ack, Tick(6), "every falling tick was sent");
    let server = m.room.actors[&you].body;
    assert!(server.vz < 0.0, "still falling");
    assert_eq!(server, me);
}

#[test]
fn a_bundle_of_inputs_is_taken_one_per_tick() {
    let mut room = Room::new(11);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    let bundle = (1..=INPUT_BUNDLE as u32)
        .map(|t| Input {
            tick: Tick(t),
            mv: Vec2::new(1.0, 0.0),
            ..Input::default()
        })
        .collect();
    room.frame(ConnId(1), &wire::encode(&ClientMsg::Inputs(bundle))).expect("a valid bundle");
    for t in 1..=INPUT_BUNDLE as u32 {
        room.tick();
        assert_eq!(room.humans[&a].ack, Tick(t));
    }
    room.tick();
    assert_eq!(room.humans[&a].ack, Tick(INPUT_BUNDLE as u32), "starved, not advanced");
}

/// Lifts `who`, whole, `h` metres over where it stands and ticks until
/// it lands; returns the events of that tick.
fn drop_from(room: &mut Room, who: ActorId, h: f32) -> Vec<Event> {
    let x = room.actors.get_mut(&who).expect("hero");
    x.hp = x.max_hp();
    x.body.z += h;
    for _ in 0..80 {
        room.tick();
        if room.actors[&who].body.vz == 0.0 {
            return room.events.iter().map(|e| e.1).collect();
        }
    }
    panic!("never landed");
}

#[test]
fn a_long_fall_hurts_and_a_longer_one_downs() {
    let mut room = Room::new(19);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    room.tick();
    let full = room.actors[&a].max_hp();
    let hit = |events: &[Event]| events.iter().any(|e| matches!(e, Event::Hit { target, .. } if *target == a));

    let events = drop_from(&mut room, a, 3.0);
    assert_eq!(room.actors[&a].hp, full, "3 m is safe");
    assert!(!hit(&events));

    let events = drop_from(&mut room, a, 10.0);
    let hp = room.actors[&a].hp;
    assert!(hp < full * 2 / 3 && hp > 0, "10 m hurts: {hp} of {full}");
    assert!(room.actors[&a].alive());
    assert!(hit(&events));

    let events = drop_from(&mut room, a, 14.0);
    assert!(!room.actors[&a].alive(), "14 m downs");
    assert!(events.iter().any(|e| matches!(e, Event::Downed { who } if *who == a)));
}

#[test]
fn bot_and_beast_kinds_are_drawn_from_world_spawns() {
    let mut room = Room::new(16);
    join(&mut room, 1, "Ann", Class::Fighter);
    ticks(&mut room, 5);
    let bots = room.actors.values().filter(|a| a.hero().is_some_and(|h| !h.human)).count();
    assert!(bots >= 3, "town 1's tavern");
    for a in room.actors.values() {
        if let Kind::Beast(b) = &a.kind {
            assert!(b.level >= 1);
        }
    }
}

fn walk(room: &mut Room, conn: u64, tick: u32) {
    let input = Input {
        tick: Tick(tick),
        mv: Vec2::new(1.0, 0.0),
        yaw: 0.0,
        ..Input::default()
    };
    room.frame(ConnId(conn), &wire::encode(&ClientMsg::Input(input))).expect("a valid input");
}

#[test]
fn a_reloaded_client_moves_at_once_though_it_counts_inputs_from_one_again() {
    let mut room = Room::new(11);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    for t in 1..=40 {
        walk(&mut room, 1, t);
        room.tick();
    }
    let mut again = hello("Ann", Class::Fighter);
    if let Ok(ClientMsg::Hello { name, hero, save, world, .. }) = wire::decode_client(&again) {
        again = wire::encode(&ClientMsg::Hello {
            name,
            hero,
            save,
            world,
            resume: Some(a),
        });
    }
    let step = room.join(ConnId(2), &again).expect("resumes");
    assert_eq!(welcomed(&step, ConnId(2)), a);
    let before = room.actors[&a].body.pos;
    for t in 1..=5 {
        walk(&mut room, 2, t);
        room.tick();
    }
    assert!(
        room.actors[&a].body.pos.distance(before) > 0.5,
        "the resumed hero should walk on its new inputs"
    );
}

#[test]
fn a_town_on_a_chunk_corner_spawns_each_of_its_heroes_once() {
    let mut room = Room::new(10);
    join(&mut room, 1, "Ann", Class::Fighter);
    ticks(&mut room, 2);
    let bots: Vec<Vec2> = room
        .actors
        .values()
        .filter(|a| a.hero().is_some_and(|h| !h.human))
        .map(|a| a.body.pos)
        .collect();
    assert!(!bots.is_empty(), "town 1 has heroes");
    for (i, a) in bots.iter().enumerate() {
        for b in &bots[i + 1..] {
            assert!(a.distance(*b) > 0.5, "two heroes stand at {a:?}");
        }
    }
}

#[test]
fn a_player_cannot_ask_for_themselves_the_downed_the_away_or_a_beast() {
    let mut room = Room::new(9);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    let b = join(&mut room, 2, "Bo", Class::Archer);
    room.tick();
    let asked = |room: &Room| !room.parties[&a].requests.is_empty() || !room.parties[&b].requests.is_empty();

    act(&mut room, 2, ask(b));
    assert!(!asked(&room), "not yourself");

    room.actors.get_mut(&a).expect("hero").status = Status::Downed { until: u32::MAX };
    act(&mut room, 2, ask(a));
    assert!(!asked(&room), "not a downed player");

    room.actors.get_mut(&a).expect("hero").status = Status::Alive;
    let wolf = put_beast(&mut room, Species::Wolf, 1, Vec2::new(150.0, 150.0));
    act(&mut room, 2, ask(wolf));
    assert!(!asked(&room), "not a beast");

    room.leave(ConnId(1));
    act(&mut room, 2, ask(a));
    assert!(!asked(&room), "not an away player");
}

fn hello_from(name: &str, world: WorldSave) -> Vec<u8> {
    wire::encode(&ClientMsg::Hello {
        name: name.into(),
        hero: NewHero {
            class: Class::Fighter,
            female: false,
        },
        save: None,
        world: Some(world),
        resume: None,
    })
}

#[test]
fn a_room_takes_the_furthest_progress_any_joiner_brings() {
    let mut room = Room::new(11);
    room.join(ConnId(1), &hello_from("Ann", WorldSave { seed: 77, reached: 1 })).expect("joins");
    // A guardian for town 3 already stands at its gate.
    let gate = room.map().route.towns[3];
    let guardian = room.spawn_beast(Species::Guardian, 10, gate, ChunkKey::of(gate), Some(3));
    room.tick();
    assert_eq!(room.reached, 1);

    room.join(ConnId(2), &hello_from("Bo", WorldSave { seed: 77, reached: 3 })).expect("joins");
    assert_eq!(room.reached, 3);
    assert!((1..=3).all(|t| room.map().gate_open(t)));
    assert!(!room.actors.contains_key(&guardian), "a guardian of an open gate is gone");

    room.join(ConnId(3), &hello_from("Cy", WorldSave { seed: 77, reached: 2 })).expect("joins");
    assert_eq!(room.reached, 3, "less progress never lowers it");

    room.join(ConnId(4), &hello_from("Di", WorldSave { seed: 5, reached: 6 })).expect("joins");
    assert_eq!(room.reached, 3, "another world's progress doesn't count");

    let step = room.tick();
    let told = step
        .send
        .iter()
        .any(|(_, f)| matches!(wire::decode_server(f.as_bytes()), Ok(ServerMsg::World(w)) if w.reached == 3));
    assert!(told, "everyone's browser learns the new furthest town");
}

#[test]
fn a_hero_opens_the_towns_it_reached_in_another_room() {
    let mut save = CharacterSave::new(Class::Fighter, false);
    save.town = 2;
    save.furthest = 3;
    let mut room = Room::new(21);
    room.join(
        ConnId(1),
        &wire::encode(&ClientMsg::Hello {
            name: "Ann".into(),
            hero: NewHero {
                class: Class::Fighter,
                female: false,
            },
            save: Some(save),
            world: None,
            resume: None,
        }),
    )
    .expect("joins");
    let a = room.host.expect("host");
    assert_eq!(room.reached, 3);
    assert!((1..=3).all(|t| room.map().gate_open(t)));
    assert!(!room.map().gate_open(4));
    let town = room.map().route.towns[2];
    assert!(room.actors[&a].body.pos.distance(town) < 8.0, "it wakes in its own town");

    // Saving at an earlier town keeps the furthest one.
    room.place(a, room.map().route.towns[1]);
    ticks(&mut room, 2);
    let back = room.save_of(a).expect("a save");
    assert_eq!((back.town, back.furthest), (1, 3));
}

#[test]
fn an_accepted_player_teleports_to_whom_they_asked_for() {
    let mut room = Room::new(12);
    let host = join(&mut room, 1, "Ann", Class::Fighter);
    let b = join(&mut room, 2, "Bo", Class::Archer);
    let c = join(&mut room, 3, "Cy", Class::Healer);
    room.tick();
    let far = Vec2::new(300.0, -250.0);
    room.place(host, far);

    act(&mut room, 2, ask(host));
    act(&mut room, 1, Action::Decide { who: b, accept: true });
    assert!(room.actors[&b].body.pos.distance(far) < 3.0);

    let home = room.actors[&c].body.pos;
    room.actors.get_mut(&c).expect("hero").status = Status::Downed { until: u32::MAX };
    act(&mut room, 3, ask(host));
    act(&mut room, 1, Action::Decide { who: c, accept: true });
    assert_eq!(room.party_of(c), Some(host));
    assert_eq!(room.actors[&c].body.pos, home, "a downed player stays put");
}

/// Ann leads, far off at `far` from Bo, who asks to run to her and is let
/// in. Returns their ids.
fn running(room: &mut Room, far: Vec2) -> (ActorId, ActorId) {
    let a = join(room, 1, "Ann", Class::Fighter);
    let b = join(room, 2, "Bo", Class::Archer);
    room.tick();
    let from = room.actors[&b].body.pos;
    room.place(a, from + far);
    act(room, 2, Action::Ask { to: a, way: Way::Run });
    act(room, 1, Action::Decide { who: b, accept: true });
    assert_eq!(room.party_of(b), Some(a));
    (a, b)
}

#[test]
fn an_accepted_runner_runs_at_ten_times_its_pace_and_walks_once_there() {
    let mut room = Room::new(13);
    let start = Vec2::new(300.0, -250.0);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    let b = join(&mut room, 2, "Bo", Class::Archer);
    room.tick();
    room.place(b, start);
    room.place(a, start + Vec2::new(60.0, 0.0));
    act(&mut room, 2, Action::Ask { to: a, way: Way::Run });
    act(&mut room, 1, Action::Decide { who: b, accept: true });
    let pace = crate::stats::BASE_SPEED * room.actors[&b].hero().expect("hero").derived.speed / TICK_HZ as f32;

    let before = room.actors[&b].body.pos;
    room.tick();
    let ran = room.actors[&b].body.pos.distance(before);
    assert!(room.actors[&b].state(room.now).rushing());
    assert!(ran > 6.0 * pace && ran <= 10.0 * pace + 0.01, "ran {ran} at a pace of {pace}");

    let mut said = Vec::new();
    for _ in 0..40 {
        said.extend(told(&mut room, 2));
        if !room.actors[&b].state(room.now).rushing() {
            break;
        }
    }
    assert!(said.iter().any(|n| n == "You reach Ann."), "{said:?}");
    assert!(room.actors[&b].body.pos.distance(room.actors[&a].body.pos) <= RUSH_ARRIVE);

    // Back on its own feet, at its own pace.
    let before = room.actors[&b].body.pos;
    act_input(&mut room, 2, b);
    room.tick();
    let walked = room.actors[&b].body.pos.distance(before);
    assert!(walked <= pace + 0.01, "walked {walked} at a pace of {pace}");
}

/// One input for conn's hero, walking straight on.
fn act_input(room: &mut Room, conn: u64, id: ActorId) {
    let tick = room.humans[&id].ack;
    let input = Input {
        tick: Tick(tick.0 + 1),
        mv: Vec2::new(1.0, 0.0),
        yaw: room.actors[&id].body.yaw,
        ..Input::default()
    };
    room.frame(ConnId(conn), &wire::encode(&ClientMsg::Input(input))).expect("an input");
}

#[test]
fn a_runner_that_is_blocked_goes_straight_there() {
    let mut room = Room::new(14);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    let b = join(&mut room, 2, "Bo", Class::Archer);
    room.tick();
    // The widest house in the first town, between them.
    let town = room.map().route.towns[0];
    let mut solids = Vec::new();
    room.map().solids_near(town, 60.0, &mut solids);
    let house = solids
        .iter()
        .filter_map(|s| match s {
            crate::geom::Footprint::Aabb(b) => Some(*b),
            _ => None,
        })
        .max_by(|x, y| (x.max.x - x.min.x).total_cmp(&(y.max.x - y.min.x)))
        .expect("a house in town");
    let mid = (house.min.y + house.max.y) / 2.0;
    room.place(b, Vec2::new(house.min.x - 1.0, mid));
    room.place(a, Vec2::new(house.max.x + 1.0, mid));
    act(&mut room, 2, Action::Ask { to: a, way: Way::Run });
    act(&mut room, 1, Action::Decide { who: b, accept: true });

    let mut said = Vec::new();
    for _ in 0..TICK_HZ * 3 {
        said.extend(told(&mut room, 2));
    }
    assert!(said.iter().any(|n| n.starts_with("The way is blocked")), "{said:?}");
    assert!(room.actors[&b].body.pos.distance(room.actors[&a].body.pos) < 3.0);
    assert!(!room.actors[&b].state(room.now).rushing());
}

#[test]
fn a_run_stops_when_the_one_it_runs_to_falls_or_leaves() {
    let mut room = Room::new(15);
    let (a, b) = running(&mut room, Vec2::new(200.0, 0.0));
    room.tick();
    room.actors.get_mut(&a).expect("hero").status = Status::Downed { until: u32::MAX };
    assert!(told(&mut room, 2).iter().any(|n| n == "You stop running."));
    assert!(!room.actors[&b].state(room.now).rushing());

    let mut room = Room::new(16);
    let (_, b) = running(&mut room, Vec2::new(200.0, 0.0));
    room.tick();
    room.frame(ConnId(1), &wire::encode(&ClientMsg::Leave)).expect("leave");
    room.tick();
    assert!(room.actors[&b].hero().expect("hero").rush.is_none());
}

#[test]
fn a_party_member_runs_to_another_without_asking() {
    let mut room = Room::new(17);
    let (a, b) = running(&mut room, Vec2::new(2.0, 0.0));
    ticks(&mut room, 2);
    room.place(a, room.actors[&b].body.pos + Vec2::new(80.0, 0.0));
    act(&mut room, 2, Action::Ask { to: a, way: Way::Run });
    assert!(room.parties[&a].requests.is_empty());
    assert!(room.actors[&b].hero().expect("hero").rush.is_some_and(|r| r.to == a));
}

fn undo_ready(room: &mut Room, gold: u32) -> ActorId {
    let a = join(room, 1, "Ann", Class::Fighter);
    room.tick();
    room.with_hero(a, |h| {
        h.pack.add_gold(gold);
        h.level = 2;
        h.pack.add_item(Item::plain(Base::Sword, 2), h.slots());
        h.pack.add_potion(Potion::Health, 2);
        h.points = 2;
        h.refresh();
    });
    a
}

#[test]
fn a_hero_wears_nothing_above_its_level() {
    let mut room = Room::new(13);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    room.tick();
    room.with_hero(a, |h| {
        h.level = 3;
        h.pack.items.clear();
        h.pack.add_item(Item::plain(Base::Sword, 4), h.slots());
        h.pack.add_item(Item::plain(Base::Sword, 3), h.slots());
    });
    act(&mut room, 1, Action::Equip(0));
    let h = room.actors[&a].hero().expect("hero");
    assert_eq!(h.gear.get(Slot::MainHand).map(|i| i.level), Some(1), "a level 4 sword is refused");
    act(&mut room, 1, Action::Equip(1));
    let h = room.actors[&a].hero().expect("hero");
    assert_eq!(h.gear.get(Slot::MainHand).map(|i| i.level), Some(3), "its own level it wears");
}

#[test]
fn undo_takes_back_each_of_the_six_actions_exactly() {
    let wares = [
        Action::Discard(0),
        Action::Sell(0),
        Action::Buy(Ware::Potion(Potion::Blood)),
        Action::Buy(Ware::Item(Base::Sword)),
        Action::Spend(Attr::Strength),
        Action::Equip(0),
        Action::Unequip(Slot::MainHand),
    ];
    for action in wares {
        let mut room = Room::new(13);
        let a = undo_ready(&mut room, 500);
        let before = room.kit(a).expect("kit");
        act(&mut room, 1, action);
        assert_ne!(room.kit(a), Some(before.clone()), "{action:?} changed nothing");
        assert!(room.sheet(a).expect("sheet").undo.is_some(), "{action:?} offers undo");
        act(&mut room, 1, Action::Undo);
        assert_eq!(room.kit(a), Some(before.clone()), "{action:?} undone");
        assert!(room.sheet(a).expect("sheet").undo.is_none());
        act(&mut room, 1, Action::Undo);
        assert_eq!(room.kit(a), Some(before), "a second undo does nothing");
    }
}

#[test]
fn undoing_a_drink_takes_back_the_health_it_gave() {
    let mut room = Room::new(14);
    let a = undo_ready(&mut room, 0);
    let max = room.actors[&a].max_hp();
    room.actors.get_mut(&a).expect("hero").hp = max / 4;
    let before = room.kit(a).expect("kit");
    act(&mut room, 1, Action::Drink(Potion::Health));
    assert!(room.actors[&a].hp > max / 4);
    act(&mut room, 1, Action::Undo);
    assert_eq!(room.kit(a), Some(before));
    assert_eq!(room.actors[&a].hp, max / 4);
}

#[test]
fn a_drink_cannot_be_undone_once_its_health_is_spent() {
    let mut room = Room::new(15);
    let a = undo_ready(&mut room, 0);
    let max = room.actors[&a].max_hp();
    room.actors.get_mut(&a).expect("hero").hp = max / 4;
    act(&mut room, 1, Action::Drink(Potion::Health));
    let after = room.kit(a);
    room.actors.get_mut(&a).expect("hero").hp = 5;
    act(&mut room, 1, Action::Undo);
    assert_eq!(room.kit(a), after, "the potion stays drunk");
    assert_eq!(room.actors[&a].hp, 5);
}

#[test]
fn undo_goes_stale_once_anything_else_touches_the_kit() {
    let mut room = Room::new(16);
    let a = undo_ready(&mut room, 500);
    act(&mut room, 1, Action::Sell(0));
    room.with_hero(a, |h| h.pack.add_gold(7));
    assert!(room.sheet(a).expect("sheet").undo.is_none());
    let after = room.kit(a);
    act(&mut room, 1, Action::Undo);
    assert_eq!(room.kit(a), after, "the sword stays sold");

    act(&mut room, 1, Action::Spend(Attr::Vitality));
    room.with_hero(a, |h| h.points += 1);
    let after = room.kit(a);
    act(&mut room, 1, Action::Undo);
    assert_eq!(room.kit(a), after, "a level-up point in between keeps the spend");
}

#[test]
fn a_revive_draught_is_not_undoable() {
    let mut room = Room::new(17);
    let a = undo_ready(&mut room, 0);
    let b = join(&mut room, 2, "Bo", Class::Archer);
    room.with_hero(a, |h| {
        h.pack.add_potion(Potion::Revive, 1);
    });
    let at = room.actors[&a].body.pos;
    let x = room.actors.get_mut(&b).expect("hero");
    x.body.pos = at + Vec2::new(1.0, 0.0);
    x.status = Status::Downed { until: u32::MAX };
    act(&mut room, 1, Action::Drink(Potion::Revive));
    assert!(room.actors[&b].alive());
    assert!(room.sheet(a).expect("sheet").undo.is_none());
    act(&mut room, 1, Action::Undo);
    assert!(room.actors[&b].alive());
}

#[test]
fn a_player_never_arrives_inside_a_wall() {
    let mut room = Room::new(18);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    let b = join(&mut room, 2, "Bo", Class::Archer);
    room.tick();
    // Ann stands just in front of the waystone, facing away from it.
    let stone = room.map().route.towns[0];
    let t = room.actors.get_mut(&a).expect("hero");
    t.body.pos = stone + Vec2::new(0.0, 1.5);
    t.body.yaw = 0.0;
    assert!(facing(t.body.yaw).y > 0.9, "facing away from the stone");
    act(&mut room, 2, ask(a));
    act(&mut room, 1, Action::Decide { who: b, accept: true });
    let at = room.actors[&b].body.pos;
    let clear = crate::physics::slide(at, at, crate::physics::BODY_RADIUS, room.map());
    assert!(at.distance(clear) < 1e-3, "inside a solid at {at:?}");
}

/// A fighter alone with a tough wolf beside it, held `up` metres over the
/// fighter's feet, swings at it for three seconds: whether a blow reached
/// the wolf, and whether a bite reached the fighter.
fn swing_at_a_wolf(up: f32) -> (bool, bool) {
    let mut room = Room::new(20);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    room.tick();
    let me = room.actors[&a].body;
    let at = me.pos + Vec2::new(0.0, 1.5);
    let wolf = put_beast(&mut room, Species::Wolf, 30, at);
    let (mut cut, mut bitten) = (false, false);
    for t in 1..=60 {
        room.actors.retain(|id, _| *id == a || *id == wolf);
        let w = room.actors.get_mut(&wolf).expect("the wolf lives");
        w.body.pos = at;
        w.body.z = me.z + up;
        let input = Input {
            tick: Tick(t),
            yaw: crate::geom::yaw_toward(at - me.pos),
            attack: true,
            ..Input::default()
        };
        room.frame(ConnId(1), &wire::encode(&ClientMsg::Input(input))).expect("input");
        room.tick();
        for (_, e) in &room.events {
            if let Event::Hit { target, .. } | Event::Dodged { target } = *e {
                cut |= target == wolf;
                bitten |= target == a;
            }
        }
    }
    (cut, bitten)
}

#[test]
fn a_wolf_on_a_ledge_five_metres_up_neither_bites_nor_is_cut() {
    assert_eq!(swing_at_a_wolf(0.0), (true, true), "level, they fight");
    assert_eq!(swing_at_a_wolf(5.0), (false, false), "five metres apart, they cannot");
}

/// A fighter facing +Z swings once with tough wolves held at each of
/// `at`, metres off its feet: which wolves the blow reached, and whether
/// it pulsed `BEHIND`.
fn one_blow(at: &[Vec2]) -> (Vec<bool>, bool) {
    let mut room = Room::new(22);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    room.tick();
    let me = room.actors[&a].body;
    let wolves: Vec<ActorId> = at.iter().map(|&d| put_beast(&mut room, Species::Wolf, 30, me.pos + d)).collect();
    room.actors.retain(|id, _| *id == a || wolves.contains(id));
    for (w, &d) in wolves.iter().zip(at) {
        let w = room.actors.get_mut(w).expect("the wolf lives");
        w.body.pos = me.pos + d;
        w.body.z = me.z;
    }
    let input = Input {
        tick: Tick(1),
        yaw: crate::geom::yaw_toward(Vec2::new(0.0, 1.0)),
        attack: true,
        ..Input::default()
    };
    room.frame(ConnId(1), &wire::encode(&ClientMsg::Input(input))).expect("input");
    room.tick();
    let reached = |w: ActorId| {
        room.events
            .iter()
            .any(|(_, e)| matches!(*e, Event::Hit { target, .. } | Event::Dodged { target } if target == w))
    };
    let flags = room.actors[&a].pulse;
    assert!(flags & flag::SWING != 0, "it swung");
    (wolves.into_iter().map(reached).collect(), flags & flag::BEHIND != 0)
}

#[test]
fn a_fighter_cuts_back_at_a_beast_behind_only_when_none_is_ahead() {
    let (ahead, behind) = (Vec2::new(0.0, 1.5), Vec2::new(0.0, -1.5));
    assert_eq!(one_blow(&[behind]), (vec![true], true), "alone behind, it is cut");
    assert_eq!(one_blow(&[ahead, behind]), (vec![true, false], false), "the one ahead comes first");
    assert_eq!(one_blow(&[Vec2::new(1.5, 0.0)]), (vec![false], false), "beside is neither");
}

/// Where a shot from `from` along `aim` burst, if it did within a
/// second, and every target it reached.
fn loose(room: &mut Room, by: ActorId, from: Body, aim: crate::combat::Aim, impact: Impact) -> (Option<Vec2>, Vec<ActorId>) {
    let s = room.actors[&by].striker(room.now);
    room.events.clear();
    room.shoot(s, from, aim, 40.0, 18.0, 1.0, crate::item::ShotLook::Bomb, impact);
    for _ in 0..TICK_HZ {
        room.fly();
    }
    let mut landed = None;
    let mut reached = Vec::new();
    for (_, e) in &room.events {
        match *e {
            Event::Burst { at, .. } => landed = Some(at),
            Event::Hit { target, .. } | Event::Dodged { target } => reached.push(target),
            _ => {}
        }
    }
    (landed, reached)
}

#[test]
fn a_shot_into_a_hillside_stops_there() {
    let mut room = Room::new(21);
    let a = join(&mut room, 1, "Ann", Class::Archer);
    room.tick();
    let (top, down) = find_cliff(room.map());
    let foot = top + down * crate::world::HEIGHT_STEP;
    room.place(a, foot);
    let from = room.actors[&a].body;
    let level = crate::combat::Aim {
        yaw: crate::geom::yaw_toward(-down),
        rise: 0.0,
    };
    let (landed, _) = loose(&mut room, a, from, level, Impact::Burst(0.1));
    let at = landed.expect("it came down");
    assert!(at.distance(foot) < 2.5, "stopped {} m out", at.distance(foot));
    let face = room.map().height(at).expect("loaded");
    assert!(face > from.z + 1.25, "in the rock, not in a tree");
}

#[test]
fn a_shot_aimed_at_a_beast_overhead_climbs_to_it_and_a_level_one_passes_under() {
    let mut room = Room::new(22);
    let a = join(&mut room, 1, "Ann", Class::Archer);
    room.tick();
    let from = room.actors[&a].body;
    let ahead = (0..16)
        .map(|i| from.pos + facing(i as f32 * 0.4) * 7.0)
        .find(|p| crate::physics::clear_line(from.pos, *p, room.map()))
        .expect("a clear line out of town's middle");
    let wolf = put_beast(&mut room, Species::Wolf, 30, ahead);
    let w = room.actors.get_mut(&wolf).expect("wolf");
    w.body.pos = ahead;
    w.body.z = from.z + 4.0;
    let toward = Body {
        yaw: crate::geom::yaw_toward(ahead - from.pos),
        ..from
    };

    let aim = room.aim(toward, 18.0);
    assert!(aim.rise > 0.2, "{aim:?}");
    let (_, reached) = loose(&mut room, a, toward, aim, Impact::Single);
    assert_eq!(reached, vec![wolf]);

    let level = crate::combat::Aim { rise: 0.0, ..aim };
    let (_, reached) = loose(&mut room, a, toward, level, Impact::Single);
    assert!(reached.is_empty(), "{reached:?}");
}

#[test]
fn loot_is_out_of_reach_three_metres_up() {
    let mut room = Room::new(23);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    room.tick();
    let me = room.actors[&a].body;
    room.drop_loot(me.pos, Goods::Gold(5));
    for l in room.loot.values_mut() {
        l.pos = me.pos;
    }
    room.actors.get_mut(&a).expect("hero").body.z += 3.0;
    room.tick();
    assert_eq!(room.loot.len(), 1, "too high to reach");
    ticks(&mut room, 20);
    assert!(room.loot.is_empty(), "picked up on landing");
}

fn climbed_in(m: &mut Mirror, ticks: u32) -> f32 {
    let (top, down) = find_cliff(m.room.map());
    let you = m.replica.you();
    m.room.place(you, top + down * 8.0);
    let (low, high, _) = m.walk(crate::geom::yaw_toward(-down), 0.0, ticks, |_| false);
    high - low
}

#[test]
fn climbing_picks_climb_faster_and_the_replica_knows() {
    let mut bare = Mirror::new(15);
    let without = climbed_in(&mut bare, 30);

    let mut picked = Mirror::new(15);
    let you = picked.replica.you();
    picked.room.with_hero(you, |h| {
        h.gear.put(Slot::Gloves, Item::plain(Base::ClimbingPicks, 1));
        h.refresh();
    });
    let with = climbed_in(&mut picked, 30);
    assert!(with > without * 1.5, "picks climbed {with} m, bare hands {without} m");
}

#[test]
fn wind_fire_wheels_roll_far_faster_and_the_replica_knows() {
    let rolled = |wheels: bool| {
        let mut m = Mirror::new(15);
        let you = m.replica.you();
        if wheels {
            m.room.with_hero(you, |h| {
                h.gear.put(Slot::Boots, Item::plain(Base::WindFireWheels, 1));
                h.refresh();
            });
        }
        let from = m.room.actors[&you].body.pos;
        m.walk(0.0, 0.0, 20, |_| false);
        m.room.actors[&you].body.pos.distance(from)
    };
    let (walked, rolled) = (rolled(false), rolled(true));
    assert!(rolled > walked * 2.0, "wheels rolled {rolled} m, feet walked {walked} m");
}

#[test]
fn a_leap_draught_jumps_higher_for_a_while_and_the_replica_knows() {
    let mut m = Mirror::new(15);
    let you = m.replica.you();
    let hop = |m: &mut Mirror| {
        let (low, high, _) = m.walk(0.0, 0.0, 20, |i| i == 0);
        high - low
    };
    let plain = hop(&mut m);

    m.room.with_hero(you, |h| {
        h.pack.add_potion(Potion::Leap, 1);
    });
    act(&mut m.room, 1, Action::Drink(Potion::Leap));
    let leapt = hop(&mut m);
    assert!(leapt > 2.5 * plain, "leapt {leapt} m, plain jump {plain} m");
    assert_eq!(m.room.actors[&you].hero().expect("hero").pack.potions(Potion::Leap), 0);

    ticks(&mut m.room, LEAP_TICKS);
    let after = hop(&mut m);
    assert!(after < 1.5 * plain, "the draught wore off: {after} m");
}

#[test]
fn lava_burns_a_hero_who_wades_in_and_the_road_beside_it_does_not() {
    let mut room = Room::new(6);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    let route = room.map().route.clone();
    let n = route.legs.iter().position(|t| *t == crate::world::Theme::LavaCave).expect("a lava leg");
    let mid = route.path[4 * (n - 1) + 2];
    let map = room.map.as_mut().expect("map");
    let mut lava = None;
    for k in ChunkKey::of(mid).around(1) {
        let c = map.ensure(k).clone();
        lava = lava.or_else(|| {
            (0..32 * 32)
                .map(|i| k.origin() + Vec2::new((i % 32) as f32, (i / 32) as f32))
                .find(|p| c.pool_at(*p).is_some_and(|(pool, _)| pool == crate::world::Pool::Lava))
        });
    }
    let lava = lava.expect("lava beside the road");
    let full = room.actors[&a].max_hp();
    // Alone, under a clear sky: guardians and fireballs would muddle the count.
    let alone = |room: &mut Room| {
        for _ in 0..2 * TICK_HZ {
            room.actors.retain(|_, x| x.beast().is_none());
            room.tick();
            room.flights.clear();
        }
    };
    room.place(a, mid);
    alone(&mut room);
    assert_eq!(room.actors[&a].hp, full, "the road is safe");
    room.place(a, lava);
    alone(&mut room);
    let lost = full - room.actors[&a].hp;
    let want = (crate::physics::LAVA_BURN * 2.0 * full as f32) as u32;
    assert!(lost + 2 >= want && lost <= want + 4, "lost {lost} of {full}, want about {want}");
}

fn at_waystone(reached: u16) -> (Room, ActorId) {
    let mut room = Room::new(31);
    room.join(ConnId(1), &hello_from("Ann", WorldSave { seed: 77, reached })).expect("joins");
    let a = room.host.expect("host");
    room.place(a, room.map().route.towns[0]);
    room.tick();
    (room, a)
}

#[test]
fn a_hero_travels_from_one_open_town_to_another_and_saves_there() {
    let (mut room, a) = at_waystone(1);
    act(&mut room, 1, Action::Travel(1));
    let there = room.map().route.towns[1];
    assert!(room.actors[&a].body.pos.distance(there) < 6.0);
    ticks(&mut room, 2);
    assert_eq!(room.actors[&a].hero().expect("hero").saved_town, 1);
}

#[test]
fn the_waystone_does_not_reach_a_town_whose_gate_is_shut() {
    let (mut room, a) = at_waystone(1);
    let home = room.actors[&a].body.pos;
    act(&mut room, 1, Action::Travel(2));
    assert_eq!(room.actors[&a].body.pos, home);
}

#[test]
fn a_hero_outside_every_town_cannot_travel() {
    let (mut room, a) = at_waystone(1);
    let far = Vec2::new(200.0, 200.0);
    room.place(a, far);
    room.tick();
    act(&mut room, 1, Action::Travel(1));
    assert_eq!(room.actors[&a].body.pos, far);
}

#[test]
fn a_fighter_retrains_as_an_archer_in_town_with_every_point_back() {
    let (mut room, a) = at_waystone(1);
    room.with_hero(a, |h| {
        h.level = 6;
        h.base = Class::Fighter.base().plus(Class::Fighter.growth(), 5);
        h.points = 3;
        h.refresh();
    });
    act(&mut room, 1, Action::Retrain(Class::Archer));
    let h = room.actors[&a].hero().expect("hero");
    assert_eq!(h.class, Class::Archer);
    assert_eq!(h.base, Class::Archer.base().plus(Class::Archer.growth(), 5));
    assert_eq!(h.points, 5 * POINTS_PER_LEVEL);
    assert!(h.gear.iter().all(|(_, i)| i.base.usable_by(Class::Archer)));
    assert_eq!(h.gear.weapon_kind(), Some(Base::Bow));
    assert!(h.pack.items.iter().any(|i| i.base == Base::Sword));
    assert!(h.pack.items.iter().any(|i| i.base == Base::Shield));
    let save = CharacterSave {
        class: h.class,
        level: h.level,
        base: h.base,
        points: h.points,
        gear: h.gear.clone(),
        pack: h.pack.clone(),
        ..CharacterSave::new(Class::Archer, false)
    };
    assert!(save.sanitized().is_some(), "a retrained hero's save loads");
}

#[test]
fn a_hero_retrained_back_takes_up_its_old_weapon_from_the_pack() {
    let (mut room, a) = at_waystone(1);
    act(&mut room, 1, Action::Retrain(Class::Archer));
    act(&mut room, 1, Action::Retrain(Class::Fighter));
    let h = room.actors[&a].hero().expect("hero");
    assert_eq!(h.gear.weapon_kind(), Some(Base::Sword), "not bare-handed with a sword in the pack");
    assert!(h.pack.items.iter().any(|i| i.base == Base::Bow));
    assert!(!h.pack.items.iter().any(|i| i.base == Base::Sword));
}

#[test]
fn a_hero_outside_every_town_cannot_retrain() {
    let (mut room, a) = at_waystone(1);
    room.place(a, Vec2::new(200.0, 200.0));
    room.tick();
    act(&mut room, 1, Action::Retrain(Class::Healer));
    assert_eq!(room.actors[&a].hero().expect("hero").class, Class::Fighter);
}

#[test]
fn a_hero_whose_pack_cannot_take_its_unfit_gear_keeps_its_class() {
    let (mut room, a) = at_waystone(1);
    room.with_hero(a, |h| {
        h.pack.items = vec![Item::plain(Base::Leather, 1); crate::item::BACKPACK - 1];
    });
    act(&mut room, 1, Action::Retrain(Class::Healer));
    let h = room.actors[&a].hero().expect("hero");
    assert_eq!(h.class, Class::Fighter);
    assert_eq!(h.gear.weapon_kind(), Some(Base::Sword));
}

#[test]
fn a_beast_at_its_leash_turns_for_home_once_not_every_tick() {
    let mut room = Room::new(23);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    let home = Vec2::new(200.0, 200.0);
    room.place(a, home + Vec2::new(44.0, 0.0));
    let wolf = put_beast(&mut room, Species::Wolf, 1, home);
    room.place(wolf, home + Vec2::new(39.5, 0.0));
    let mut yaw = room.actors[&wolf].body.yaw;
    let mut turns = 0;
    for _ in 0..40 {
        room.tick();
        let now = room.actors[&wolf].body.yaw;
        let turn = (now - yaw).rem_euclid(std::f32::consts::TAU);
        turns += usize::from(turn > 2.0 && turn < std::f32::consts::TAU - 2.0);
        yaw = now;
    }
    assert!(turns <= 1, "it turned about {turns} times");
    assert!(room.actors[&wolf].body.pos.distance(home) < 39.0, "it went home");
}

#[test]
fn a_hero_hands_an_item_to_another_beside_it_but_not_across_the_field() {
    let mut room = Room::new(13);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    let b = join(&mut room, 2, "Bo", Class::Archer);
    room.tick();
    let at = room.actors[&a].body.pos;
    room.with_hero(a, |h| {
        h.pack.items.clear();
        h.pack.add_item(Item::plain(Base::Bow, 1), h.slots());
    });
    room.with_hero(b, |h| h.pack.items.clear());

    room.place(b, at + Vec2::new(30.0, 0.0));
    act(&mut room, 1, Action::Give { item: 0, to: b });
    assert_eq!(room.actors[&a].hero().expect("hero").pack.items.len(), 1, "too far to hand over");

    room.place(b, at + Vec2::new(2.0, 0.0));
    act(&mut room, 1, Action::Give { item: 0, to: b });
    assert!(room.actors[&a].hero().expect("hero").pack.items.is_empty());
    let bo = room.actors[&b].hero().expect("hero");
    assert_eq!(
        bo.pack.items.iter().map(|i| i.base).collect::<Vec<_>>(),
        vec![Base::Bow],
        "a player keeps it in its pack"
    );

    act(&mut room, 1, Action::Give { item: 0, to: a });
    assert!(
        room.actors[&a].hero().expect("hero").pack.items.is_empty(),
        "no giving to yourself, nor what you lack"
    );
}

#[test]
fn a_companion_puts_on_a_better_gift_at_once() {
    let mut room = Room::new(13);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    room.tick();
    let at = room.actors[&a].body.pos;
    let bot = room.spawn_bot(Class::Fighter, 4, at + Vec2::new(2.0, 0.0), 0, false, None);
    room.with_hero(bot, |h| {
        h.owner = Some(a);
        h.gear.put(Slot::MainHand, Item::plain(Base::Sword, 1));
    });
    room.with_hero(a, |h| {
        h.pack.items.clear();
        h.pack.add_item(Item::plain(Base::Sword, 4), h.slots());
    });
    act(&mut room, 1, Action::Give { item: 0, to: bot });
    let h = room.actors[&bot].hero().expect("hero");
    assert_eq!(h.gear.get(Slot::MainHand).map(|i| i.level), Some(4), "it wields the gift");
}

fn with_companion(seed: u64, class: Class, level: u8, off: Vec2) -> (Room, ActorId, ActorId) {
    let mut room = Room::new(seed);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    room.tick();
    let at = room.actors[&a].body.pos;
    let bot = room.spawn_bot(class, level, at + off, 0, false, None);
    room.with_hero(bot, |h| h.owner = Some(a));
    room.with_hero(a, |h| h.pack.items.clear());
    room.tick();
    (room, a, bot)
}

fn basket(room: &Room, who: ActorId) -> Vec<(Base, u8)> {
    room.actors[&who].hero().expect("hero").pack.items.iter().map(|i| (i.base, i.level)).collect()
}

#[test]
fn a_companion_widens_the_basket_and_its_leaving_keeps_what_overflows() {
    let (mut room, a, _) = with_companion(13, Class::Fighter, 3, Vec2::new(2.0, 0.0));
    assert_eq!(room.sheet(a).map(|s| s.slots), Some(60));
    room.with_hero(a, |h| while h.pack.add_item(Item::plain(Base::Cap, 1), h.slots()) {});
    assert_eq!(basket(&room, a).len(), 60);

    let bot = room.companions_of(a)[0];
    act(&mut room, 1, Action::Dismiss(bot));
    room.tick();
    assert_eq!(room.sheet(a).map(|s| s.slots), Some(30));
    assert_eq!(basket(&room, a).len(), 60, "nothing over the cap is lost");
    room.with_hero(a, |h| {
        assert!(!h.pack.add_item(Item::plain(Base::Cap, 1), h.slots()), "but nothing more goes in")
    });
}

#[test]
fn a_companion_picks_up_loot_into_its_players_basket() {
    let (mut room, a, bot) = with_companion(13, Class::Fighter, 3, Vec2::new(30.0, 0.0));
    let at = room.actors[&bot].body.pos;
    room.with_hero(a, |h| while h.pack.add_item(Item::plain(Base::Cap, 1), h.slots()) {});
    room.drop_loot(at, Goods::Item(Item::plain(Base::Bow, 3)));
    for l in room.loot.values_mut() {
        l.pos = at;
    }
    room.tick();
    assert_eq!(room.loot.len(), 1, "a full basket takes nothing");

    room.with_hero(a, |h| h.pack.items.clear());
    for l in room.loot.values_mut() {
        l.pos = room.actors[&bot].body.pos;
    }
    let said = told(&mut room, 1);
    assert!(room.loot.is_empty());
    assert_eq!(basket(&room, a), vec![(Base::Bow, 3)]);
    assert!(basket(&room, bot).is_empty(), "the companion keeps none of it");
    assert!(said.iter().any(|s| s.contains(" found ") && s.ends_with("Bow (lv 3)")), "{said:?}");
}

#[test]
fn a_companion_far_off_puts_on_a_better_gift_and_its_old_one_goes_back_in_the_basket() {
    let (mut room, a, bot) = with_companion(13, Class::Fighter, 4, Vec2::new(30.0, 0.0));
    room.with_hero(bot, |h| {
        h.gear.put(Slot::MainHand, Item::plain(Base::Sword, 1));
    });
    room.with_hero(a, |h| {
        h.pack.add_item(Item::plain(Base::Sword, 4), h.slots());
    });
    act(&mut room, 1, Action::Give { item: 0, to: bot });
    let h = room.actors[&bot].hero().expect("hero");
    assert_eq!(h.gear.get(Slot::MainHand).map(|i| i.level), Some(4), "it wields the gift");
    assert_eq!(basket(&room, a), vec![(Base::Sword, 1)], "its old sword is back in the basket");
}

#[test]
fn a_companion_with_no_use_for_a_gift_leaves_it_in_the_basket() {
    let (mut room, a, bot) = with_companion(13, Class::Fighter, 4, Vec2::new(30.0, 0.0));
    room.with_hero(bot, |h| {
        h.gear.put(Slot::MainHand, Item::plain(Base::Sword, 4));
    });
    room.with_hero(a, |h| {
        h.pack.add_item(Item::plain(Base::Bow, 4), h.slots());
        h.pack.add_item(Item::plain(Base::Sword, 2), h.slots());
    });
    act(&mut room, 1, Action::Give { item: 0, to: bot });
    act(&mut room, 1, Action::Give { item: 1, to: bot });
    let said = told(&mut room, 1);
    assert_eq!(basket(&room, a), vec![(Base::Bow, 4), (Base::Sword, 2)]);
    let h = room.actors[&bot].hero().expect("hero");
    assert_eq!(h.gear.get(Slot::MainHand).map(|i| (i.base, i.level)), Some((Base::Sword, 4)));
    assert!(said.iter().any(|s| s.contains("has no use for") && s.ends_with("Bow.")), "{said:?}");
}

#[test]
fn a_companion_puts_a_ring_on_its_weaker_finger() {
    let (mut room, a, bot) = with_companion(13, Class::Fighter, 6, Vec2::new(30.0, 0.0));
    room.with_hero(bot, |h| {
        h.gear.put(Slot::Ring1, Item::plain(Base::Ring, 5));
        h.gear.put(Slot::Ring2, Item::plain(Base::Ring, 1));
    });
    room.with_hero(a, |h| {
        h.pack.add_item(Item::plain(Base::Ring, 3), h.slots());
    });
    act(&mut room, 1, Action::Give { item: 0, to: bot });
    let h = room.actors[&bot].hero().expect("hero");
    let rings = [Slot::Ring1, Slot::Ring2].map(|s| h.gear.get(s).map(|i| i.level));
    assert_eq!(rings, [Some(5), Some(3)]);
    assert_eq!(basket(&room, a), vec![(Base::Ring, 1)]);
}

#[test]
fn swimming_wears_a_hero_down_slowly_but_never_drowns_it() {
    let mut room = Room::new(3);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    let river = *room.map().route.rivers.values().next().expect("a river on the road");
    // Alone, so no crocodile bites.
    let alone = |room: &mut Room, n: u32| {
        for _ in 0..n {
            room.actors.retain(|id, _| *id == a);
            room.tick();
        }
    };
    // Health after ten seconds from half, out of a fight or in one.
    let mend = |room: &mut Room, fighting: bool| {
        let x = room.actors.get_mut(&a).expect("a");
        x.hp = x.max_hp() / 2;
        x.hurt_at = 0;
        let half = x.hp;
        for _ in 0..10 {
            if fighting {
                let now = room.now;
                room.actors.get_mut(&a).expect("a").hurt_at = now;
            }
            alone(room, TICK_HZ);
        }
        (half, room.actors[&a].hp)
    };

    let town = room.map().route.towns[0];
    room.place(a, town);
    alone(&mut room, 6 * TICK_HZ);
    let (half, ashore) = mend(&mut room, false);
    room.place(a, river.center);
    alone(&mut room, TICK_HZ);
    assert!(crate::physics::swimming(room.map(), room.actors[&a].body), "{:?}", room.actors[&a].body);
    let (_, afloat) = mend(&mut room, false);
    assert!(
        half < afloat && afloat < ashore,
        "a calm swimmer mends, slower than ashore: {half} -> {afloat}, ashore {ashore}"
    );
    let (_, fighting) = mend(&mut room, true);
    assert!(fighting < half, "in a fight the water wears it down: {half} -> {fighting}");

    room.actors.get_mut(&a).expect("a").hp = 1;
    room.actors.get_mut(&a).expect("a").hurt_at = room.now;
    alone(&mut room, 3 * TICK_HZ);
    assert_eq!(room.actors[&a].hp, 1, "the water alone never downs it");
    assert!(room.actors[&a].alive());
}

/// Bitten by `species` at `level` until a bite lands, then left alone: the
/// hero's speed, dexterity, and health, and the seconds left.
fn bitten(room: &mut Room, a: ActorId, species: Species, level: u8) -> (f32, u16, u32) {
    let at = room.actors[&a].body.pos + Vec2::new(1.0, 0.0);
    let spider = put_beast(room, species, level, at);
    let bite = crate::actor::Striker {
        attack: 1,
        ..room.actors[&spider].striker(room.now)
    };
    let before = room.actors[&a].hero().expect("hero").poison;
    for _ in 0..100 {
        if room.actors[&a].hero().expect("hero").poison != before {
            break;
        }
        room.strike(bite, a, 1.0);
    }
    assert_ne!(room.actors[&a].hero().expect("hero").poison, before, "a bite lands");
    room.actors.retain(|id, _| *id == a);
    let h = room.actors[&a].hero().expect("hero");
    (h.derived.speed, h.derived.attrs.dex, room.actors[&a].hp)
}

#[test]
fn a_spiders_bite_poisons_slowing_and_numbing_the_more_the_stronger_the_spider() {
    let mut room = Room::new(4);
    let a = join(&mut room, 1, "Ann", Class::Archer);
    let alone = |room: &mut Room, n: u32| {
        for _ in 0..n {
            room.actors.retain(|id, _| *id == a);
            room.tick();
        }
    };
    alone(&mut room, 6 * TICK_HZ);
    let whole = room.actors[&a].hero().expect("hero").derived;

    let (slow, dex, hp) = bitten(&mut room, a, Species::Spiderling, 1);
    assert!(
        slow < whole.speed && slow > whole.speed * 0.9,
        "a spiderling slows a little: {slow} of {}",
        whole.speed
    );
    assert!(dex < whole.attrs.dex, "and numbs: {dex} of {}", whole.attrs.dex);
    alone(&mut room, 10 * TICK_HZ);
    assert!(room.actors[&a].hp < hp, "poison drains and nothing heals: {} of {hp}", room.actors[&a].hp);
    assert!(room.vitals(a).expect("vitals").poisoned > 15, "the bite's seconds count down");

    let (slower, number, _) = bitten(&mut room, a, Species::GiantSpider, 5);
    assert!(slower < slow, "a stronger spider slows more: {slower} against {slow}");
    assert!(number < dex, "and numbs more: {number} against {dex}");

    alone(&mut room, (crate::actor::POISON_SECONDS + 1) * TICK_HZ);
    let h = room.actors[&a].hero().expect("hero");
    assert!(h.poison.is_none(), "it wears off");
    assert_eq!(
        (h.derived.speed, h.derived.attrs.dex),
        (whole.speed, whole.attrs.dex),
        "and the hero is whole again"
    );
    assert_eq!(room.vitals(a).expect("vitals").poisoned, 0);
    let hp = room.actors[&a].hp;
    alone(&mut room, 2 * TICK_HZ);
    assert!(room.actors[&a].hp > hp, "healing comes back");

    bitten(&mut room, a, Species::BroodMother, 10);
    room.actors.get_mut(&a).expect("a").hp = 1;
    alone(&mut room, 5 * TICK_HZ);
    assert!(room.actors[&a].alive() && room.actors[&a].hp == 1, "poison alone downs no one");
}

fn give_robe(room: &mut Room, who: ActorId, level: u8) {
    room.with_hero(who, |h| {
        assert!(h.pack.add_item(Item::plain(Base::FlyingRobe, level), h.slots()));
    });
}

/// Lifts `who`, whole, `h` metres over where it stands and ticks until it
/// lands, attacking all the way: how far it came down from where it rose,
/// and each tick aloft whether it glided, swung, and its dexterity.
fn glide_down(room: &mut Room, who: ActorId, h: f32) -> (f32, Vec<(bool, bool, u16)>) {
    let x = room.actors.get_mut(&who).expect("hero");
    x.hp = x.max_hp();
    x.body.z += h;
    x.input.attack = true;
    let from = x.body.pos;
    let mut aloft = Vec::new();
    for _ in 0..60 * TICK_HZ {
        room.tick();
        let a = &room.actors[&who];
        if a.body.vz == 0.0 {
            return (a.body.pos.distance(from), aloft);
        }
        let dex = a.hero().expect("hero").derived.attrs.dex;
        aloft.push((a.body.gliding, a.pulse & flag::SWING != 0, dex));
    }
    panic!("never landed");
}

#[test]
fn a_flying_robe_sets_its_bearer_down_far_off_and_unhurt_from_a_height_that_downs_the_bare() {
    let mut bare = Room::new(19);
    let a = join(&mut bare, 1, "Ann", Class::Fighter);
    bare.tick();
    drop_from(&mut bare, a, 30.0);
    assert!(!bare.actors[&a].alive(), "30 m downs a bare-handed hero");

    let mut room = Room::new(19);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    room.tick();
    give_robe(&mut room, a, 1);
    let full = room.actors[&a].max_hp();
    let (far, aloft) = glide_down(&mut room, a, 30.0);
    assert!(aloft.iter().any(|t| t.0), "it glided");
    assert_eq!(room.actors[&a].hp, full, "and landed unhurt");
    assert!(far > 40.0, "far off: {far} m");
    assert!(!room.actors[&a].body.gliding);
}

#[test]
fn a_low_robe_ties_the_hands_and_numbs_aloft_and_a_high_one_far_less() {
    let mut room = Room::new(19);
    let a = join(&mut room, 1, "Ann", Class::Archer);
    room.tick();
    let whole = room.actors[&a].hero().expect("hero").derived.attrs.dex;

    give_robe(&mut room, a, 1);
    let (_, aloft) = glide_down(&mut room, a, 20.0);
    let gliding: Vec<_> = aloft.iter().filter(|t| t.0).collect();
    assert!(gliding.len() > 2 * TICK_HZ as usize);
    assert!(gliding.iter().all(|t| !t.1), "no shot from a level 1 robe");
    assert!(
        gliding.iter().all(|t| t.2 < whole * 3 / 4),
        "numbed to about half: {:?} of {whole}",
        gliding[0].2
    );
    assert!(aloft.iter().filter(|t| !t.0).any(|t| t.1), "it shoots while falling, before the robe opens");
    assert_eq!(room.actors[&a].hero().expect("hero").derived.attrs.dex, whole, "whole again on the ground");
    ticks(&mut room, 2 * TICK_HZ);
    assert!(
        room.actors[&a].pulse & flag::SWING != 0 || room.actors[&a].ready > room.now,
        "and it shoots again"
    );

    give_robe(&mut room, a, 30);
    let (_, aloft) = glide_down(&mut room, a, 20.0);
    let gliding: Vec<_> = aloft.iter().filter(|t| t.0).collect();
    assert!(gliding.iter().any(|t| t.1), "a level 30 robe frees the hands");
    let dex = gliding[0].2;
    assert!(dex < whole && dex > whole * 3 / 4, "and numbs a little: {dex} of {whole}");
    assert_eq!(room.actors[&a].hero().expect("hero").derived.attrs.dex, whole);
}

#[test]
fn a_flying_robe_is_carried_and_never_worn() {
    let mut room = Room::new(19);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    room.tick();
    room.with_hero(a, |h| {
        h.gear.put(Slot::Body, Item::plain(Base::Robe, 1));
    });
    give_robe(&mut room, a, 1);
    let at = room.actors[&a].hero().expect("hero").pack.items.len() - 1;
    act(&mut room, 1, Action::Equip(at as u8));
    let h = room.actors[&a].hero().expect("hero");
    assert_eq!(h.pack.items[at].base, Base::FlyingRobe, "still in the pack");
    assert_eq!(h.gear.get(Slot::Body).map(|i| i.base), Some(Base::Robe), "the armour stays on");
    assert_eq!(h.pack.robe(), Some(1));
}

#[test]
fn a_robes_glide_off_a_cliff_and_the_replica_knows() {
    let mut m = Mirror::new(15);
    let you = m.replica.you();
    give_robe(&mut m.room, you, 1);
    let (top, down) = find_cliff(m.room.map());
    m.room.place(you, top - down * 3.0);
    let (low, high, fastest) = m.walk(crate::geom::yaw_toward(down), 0.0, 200, |_| false);
    assert!(high - low > 6.0, "came down from {high} to {low}");
    assert!(fastest < 10.0, "borne down, never falling freely: {fastest}");
}

/// What one tick tells `conn`.
fn told(room: &mut Room, conn: u64) -> Vec<String> {
    room.tick()
        .send
        .iter()
        .filter(|(to, _)| *to == To::One(ConnId(conn)))
        .filter_map(|(_, f)| match wire::decode_server(f.as_bytes()) {
            Ok(ServerMsg::Notice(text)) => Some(text),
            _ => None,
        })
        .collect()
}

fn robes(room: &Room, who: ActorId) -> Vec<u8> {
    let h = room.actors[&who].hero().expect("hero");
    h.pack.items.iter().filter(|i| i.base == Base::FlyingRobe).map(|i| i.level).collect()
}

#[test]
fn a_valleys_rack_hands_each_hero_who_comes_by_one_robe_and_its_companion_too() {
    let mut room = Room::new(10);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    ticks(&mut room, 2);
    let bot = room
        .actors
        .values()
        .find(|x| x.hero().is_some_and(|h| !h.human && h.owner.is_none()))
        .map(|x| x.id)
        .expect("town 1's tavern has bots");
    room.place(a, room.actors[&bot].body.pos + Vec2::new(1.0, 0.0));
    room.with_hero(a, |h| h.pack.gold = 100_000);
    act(&mut room, 1, Action::Recruit(bot));

    let v = *room.map().route.valleys.values().next().expect("a valley on the road");
    let level = room.map().route.level_at(v.rack());
    let by = v.rack() - v.ahead * 3.0;
    room.place(a, by);
    let said = told(&mut room, 1);
    assert_eq!(robes(&room, a), vec![level], "one robe of the leg's level");
    assert!(said.iter().any(|s| s.contains("Flying Robe")), "{said:?}");
    ticks(&mut room, 40);
    assert_eq!(robes(&room, a), vec![level], "and only one, however long it stays");
    assert_eq!(robes(&room, bot), vec![level], "its companion followed and took one too");

    room.place(a, by - v.ahead * 40.0);
    ticks(&mut room, 2);
    room.place(a, by);
    ticks(&mut room, 2);
    assert_eq!(robes(&room, a), vec![level], "coming back takes no second");
}

#[test]
fn a_full_backpack_leaves_the_rack_empty_handed_and_says_so_once() {
    let mut room = Room::new(10);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    room.tick();
    room.with_hero(a, |h| while h.pack.add_item(Item::plain(Base::Cap, 1), h.slots()) {});
    let v = *room.map().route.valleys.values().next().expect("a valley on the road");
    room.place(a, v.rack() - v.ahead * 3.0);
    let said = told(&mut room, 1);
    assert!(robes(&room, a).is_empty(), "no room, no robe");
    assert!(said.iter().any(|s| s.contains("backpack is full")), "{said:?}");
    let mut later = Vec::new();
    for _ in 0..20 {
        later.extend(told(&mut room, 1));
    }
    assert!(!later.iter().any(|s| s.contains("backpack is full")), "said once: {later:?}");
    assert!(robes(&room, a).is_empty());
    let pos = room.actors[&a].body.pos;
    let x = room.actors.get_mut(&a).expect("a");
    x.body.z += 30.0;
    for _ in 0..TICK_HZ * 2 {
        room.tick();
    }
    assert!(!room.actors[&a].body.gliding, "and with no robe it cannot glide");
    assert!(room.actors[&a].body.pos.distance(pos) < 5.0);
}

#[test]
fn a_companion_follows_its_player_off_the_cliff_top_and_over_the_valley() {
    let mut room = Room::new(10);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    ticks(&mut room, 2);
    let bot = room
        .actors
        .values()
        .find(|x| x.hero().is_some_and(|h| !h.human && h.owner.is_none()))
        .map(|x| x.id)
        .expect("town 1's tavern has bots");
    room.place(a, room.actors[&bot].body.pos + Vec2::new(1.0, 0.0));
    room.with_hero(a, |h| h.pack.gold = 100_000);
    act(&mut room, 1, Action::Recruit(bot));

    let v = *room.map().route.valleys.values().next().expect("a valley on the road");
    room.place(a, v.rack() - v.ahead * 4.0);
    ticks(&mut room, 20);
    let yaw = crate::geom::yaw_toward(v.ahead);
    let mut glided = BTreeSet::new();
    for t in 0..40 * TICK_HZ {
        let input = Input {
            tick: Tick(t + 1),
            mv: Vec2::new(1.0, 0.0),
            yaw,
            ..Input::default()
        };
        room.frame(ConnId(1), &wire::encode(&ClientMsg::Input(input))).expect("input");
        room.tick();
        for who in [a, bot] {
            if room.actors[&who].body.gliding {
                glided.insert(who);
            }
        }
    }
    assert!(glided.contains(&a) && glided.contains(&bot), "both glided: {glided:?}");
    for who in [a, bot] {
        let (along, _) = v.place(room.actors[&who].body.pos);
        assert!(along > v.rims().1, "{who:?} is over the far rim, {along} m past the middle");
    }
}

#[test]
fn a_wolf_turned_away_swings_round_slower_than_a_snap_and_bites_only_once_it_faces_its_foe() {
    let mut room = Room::new(20);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    room.tick();
    let me = room.actors[&a].body;
    let at = me.pos + Vec2::new(0.0, 1.5);
    let wolf = put_beast(&mut room, Species::Wolf, 30, at);
    room.actors.retain(|id, _| *id == a || *id == wolf);
    let w = room.actors.get_mut(&wolf).expect("the wolf lives");
    w.body.yaw = crate::geom::yaw_toward(at - me.pos);
    if let Kind::Beast(b) = &mut w.kind {
        b.target = Some(a);
    }
    let mut yaws = Vec::new();
    let mut bitten_at = None;
    for t in 1..=40 {
        room.actors.get_mut(&wolf).expect("the wolf lives").body.pos = at;
        room.tick();
        yaws.push(room.actors[&wolf].body.yaw);
        if bitten_at.is_none()
            && room
                .events
                .iter()
                .any(|(_, e)| matches!(*e, Event::Hit { target, .. } | Event::Dodged { target } if target == a))
        {
            bitten_at = Some(t);
        }
    }
    let toward = crate::geom::yaw_toward(me.pos - at);
    let off = |y: f32| ((toward - y + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI).abs();
    assert!(off(yaws[0]) > 2.5, "a tick on, still mostly turned away: {}", off(yaws[0]));
    let t = bitten_at.expect("it turns and bites");
    assert!(t >= 8, "no bite before it has turned: tick {t}");
    assert!(off(yaws[t as usize - 1]) <= 1.0 + 1e-3, "bites only what it faces");
}

#[test]
fn a_fighter_holding_attack_circles_a_wolf_and_cuts_it_from_its_flanks_and_back() {
    use crate::footwork::Fight;
    let mut m = Mirror::as_a(20, Class::Fighter);
    for _ in 0..40 {
        m.deliver();
    }
    let you = m.replica.you();
    let start = m.room.actors[&you].body;
    let at = start.pos + Vec2::new(0.0, 2.5);
    let wolf = put_beast(&mut m.room, Species::Wolf, 30, at);
    let mut fight = Fight::default();
    let (mut flank, mut back, mut stages) = (0, 0, Vec::new());
    for _ in 0..240 {
        m.room.actors.retain(|id, _| *id == you || *id == wolf);
        let me = m.room.actors.get_mut(&you).expect("me");
        me.hp = me.max_hp();
        let w = m.room.actors.get_mut(&wolf).expect("the wolf lives");
        w.body.pos = at;
        w.hp = w.max_hp();
        let view = m.replica.view(m.now);
        let (mv, yaw, attack) = fight.steer(&view, Vec2::ZERO, 0.0, true);
        stages.extend(fight.stage(&view));
        if let Some(f) = m.replica.input(mv, yaw, attack, 0, false) {
            m.room.frame(ConnId(1), f.as_bytes()).expect("input");
        }
        m.deliver();
        if m.room
            .events
            .iter()
            .any(|(_, e)| matches!(*e, Event::Hit { target, .. } | Event::Dodged { target } if target == wolf))
        {
            let w = m.room.actors[&wolf].body;
            let to_me = m.room.actors[&you].body.pos - w.pos;
            let off = crate::geom::facing(w.yaw).dot(to_me.normalize_or_zero());
            if off < 0.5 {
                flank += 1;
            }
            if off < -0.5 {
                back += 1;
            }
        }
    }
    assert!(flank >= 3, "cut it where it was not looking, {flank} times");
    assert!(back >= 1, "and from behind, {back} times");
    // Once the wolf has stepped in to meet it, the stage holds.
    let settled = &stages[20..];
    let spread = settled.iter().map(|s| s.distance(settled[0])).fold(0.0f32, f32::max);
    assert!(spread < 0.05, "the camera's stage held still: {spread}");
}

fn errand_room(kind: crate::errand::Errand) -> (Room, ActorId) {
    let mut room = Room::new(40);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    room.map.as_mut().expect("map").route.errands[1] = kind;
    room.advance(1);
    ticks(&mut room, 2);
    (room, a)
}

fn charges(room: &Room, of: ActorId) -> Vec<ActorId> {
    room.actors.values().filter(|x| x.charge_of() == Some(of)).map(|x| x.id).collect()
}

fn beast_blow(attack: u32) -> crate::actor::Striker {
    crate::actor::Striker {
        by: ActorId(999),
        attack,
        crit: 0.0,
        hero: false,
        venom: 0.0,
    }
}

#[test]
fn each_errand_pays_once_on_reaching_the_next_town_and_is_not_offered_again() {
    use crate::errand::{Errand, HERD};
    for (kind, n) in [(Errand::Escort, 1), (Errand::Herd, HERD), (Errand::Cargo, 0)] {
        let (mut room, a) = errand_room(kind);
        assert_eq!(room.vitals(a).expect("vitals").offer, Some(kind));
        act(&mut room, 1, Action::Errand);
        assert_eq!(charges(&room, a).len(), n, "{kind:?}");
        assert_eq!(room.vitals(a).expect("vitals").offer, None, "one errand at a time");
        let gold = room.actors[&a].hero().expect("hero").pack.gold;
        let level = room.actors[&a].level();
        let xp = room.actors[&a].hero().expect("hero").xp;
        ticks(&mut room, 20);
        let view = room.vitals(a).expect("vitals").errand.expect("under way");
        assert_eq!((view.kind, view.to), (kind, 1));

        let town = room.map().route.towns[1];
        room.place(a, town);
        ticks(&mut room, 2);
        let h = room.actors[&a].hero().expect("hero");
        let (_, pay) = Errand::reward(1);
        assert_eq!(h.pack.gold, gold + pay, "{kind:?} paid");
        assert!(h.level > level || h.xp > xp, "{kind:?} paid experience");
        assert!(room.vitals(a).expect("vitals").errand.is_none());
        assert!(charges(&room, a).is_empty(), "the ward or deer stay in town");
        ticks(&mut room, 20);
        assert_eq!(room.actors[&a].hero().expect("hero").pack.gold, gold + pay, "paid once");
        assert_eq!(room.save_of(a).expect("save").errands, 1 << 1);

        room.place(a, room.map().route.towns[0]);
        ticks(&mut room, 2);
        assert_eq!(room.vitals(a).expect("vitals").offer, None, "a done leg is not offered again");
        act(&mut room, 1, Action::Errand);
        assert!(room.errands.is_empty());
    }
}

#[test]
fn a_downed_ward_fails_the_escort() {
    let (mut room, a) = errand_room(crate::errand::Errand::Escort);
    act(&mut room, 1, Action::Errand);
    let ward = charges(&room, a)[0];
    assert_eq!(room.actors[&ward].level(), 1);
    assert_eq!(room.party_heroes(a), vec![a], "a ward is no companion");
    while room.actors[&ward].alive() {
        room.strike(beast_blow(100_000), ward, 1.0);
    }
    ticks(&mut room, 1);
    assert!(room.errands.is_empty());
    assert!(!room.actors.contains_key(&ward));
    assert_eq!(room.actors[&a].hero().expect("hero").errands, 0);
}

#[test]
fn a_wolf_killing_a_herded_deer_fails_the_herd_and_pays_no_one() {
    let (mut room, a) = errand_room(crate::errand::Errand::Herd);
    act(&mut room, 1, Action::Errand);
    let deer = charges(&room, a)[0];
    let xp = room.actors[&a].hero().expect("hero").xp;
    room.actors.get_mut(&deer).expect("deer").hp = 1;
    let me = room.actors[&a].body.pos;
    let at = room.actors[&deer].body.pos;
    let wolf = put_beast(&mut room, Species::Wolf, 1, at + (at - me).normalize_or_zero() * 2.0);
    room.actors.get_mut(&wolf).expect("wolf").body.pos = at + (at - me).normalize_or_zero() * 2.0;
    for _ in 0..200 {
        if !room.actors.contains_key(&deer) {
            break;
        }
        // Only the wolf, the player, and the herd: no town helper to save it.
        room.actors.retain(|id, x| *id == a || *id == wolf || x.charge_of() == Some(a));
        room.tick();
    }
    assert!(!room.actors.contains_key(&deer), "the wolf took the deer");
    ticks(&mut room, 1);
    assert!(room.errands.is_empty());
    assert!(charges(&room, a).is_empty(), "the rest of the herd goes too");
    assert_eq!(room.actors[&a].hero().expect("hero").xp, xp, "a lost deer is no kill");
    assert!(room.cleared.is_empty(), "a herded deer belongs to no chunk");
}

#[test]
fn heroes_cannot_hurt_a_herded_deer_and_companions_leave_it_be() {
    let (mut room, a) = errand_room(crate::errand::Errand::Herd);
    let me = room.actors[&a].body.pos;
    let pal = room.spawn_bot(Class::Archer, 3, me + Vec2::new(1.0, 0.0), 1, false, None);
    room.with_hero(pal, |h| h.owner = Some(a));
    act(&mut room, 1, Action::Errand);
    let herd = charges(&room, a);
    let s = room.actors[&a].striker(room.now);
    room.strike(crate::actor::Striker { attack: 10_000, ..s }, herd[0], 1.0);
    for t in 0..100 {
        // Each tick, a deer stands right before the player's swinging blade.
        let body = room.actors[&a].body;
        room.actors.get_mut(&herd[0]).expect("deer").body.pos = body.pos + crate::geom::facing(body.yaw);
        let input = Input {
            tick: Tick(t + 1),
            yaw: body.yaw,
            attack: true,
            ..Input::default()
        };
        room.frame(ConnId(1), &wire::encode(&ClientMsg::Input(input))).expect("input");
        room.tick();
        assert!(!room.actors[&pal].input.attack, "the companion hunts no herded deer");
    }
    for d in &herd {
        let x = &room.actors[d];
        assert_eq!(x.hp, x.max_hp(), "untouched");
    }
    assert!(room.errands.contains_key(&a));
}

#[test]
fn a_wound_breaks_the_cargo_and_a_waystone_ends_it_too() {
    let (mut room, a) = errand_room(crate::errand::Errand::Cargo);
    act(&mut room, 1, Action::Errand);
    drop_from(&mut room, a, 10.0);
    assert!(room.actors[&a].alive());
    assert!(room.errands.is_empty(), "a hard landing breaks it");

    let (mut room, a) = errand_room(crate::errand::Errand::Cargo);
    act(&mut room, 1, Action::Errand);
    let at = room.actors[&a].body.pos + Vec2::new(1.5, 0.0);
    let wolf = put_beast(&mut room, Species::Wolf, 1, at);
    let hp = room.actors[&a].hp;
    for _ in 0..200 {
        if room.actors[&a].hp < hp {
            break;
        }
        room.actors.retain(|id, _| *id == a || *id == wolf);
        room.tick();
    }
    assert!(room.actors[&a].alive());
    assert!(room.errands.is_empty(), "one bite breaks it");

    let (mut room, a) = errand_room(crate::errand::Errand::Cargo);
    act(&mut room, 1, Action::Errand);
    act(&mut room, 1, Action::Travel(1));
    assert!(room.errands.is_empty(), "the waystone is no road");
    assert_eq!(room.actors[&a].hero().expect("hero").errands, 0);
}

/// What fell on `a` standing at `at` for a minute, beasts kept away and
/// health kept full: the looks that fell, and how many times it was hit.
fn under_the_sky(room: &mut Room, a: ActorId, at: Vec2) -> (Vec<crate::item::ShotLook>, usize) {
    room.place(a, at);
    room.flights.clear();
    let mut looks = Vec::new();
    let mut hits = 0;
    for _ in 0..60 * TICK_HZ {
        room.actors.retain(|_, x| x.beast().is_none());
        let full = room.actors[&a].max_hp();
        room.actors.get_mut(&a).expect("hero").hp = full;
        room.tick();
        looks.extend(room.flights.iter().map(|f| f.look));
        hits += room
            .events
            .iter()
            .filter(|(_, e)| matches!(*e, Event::Hit { target, .. } if target == a))
            .count();
    }
    looks.dedup();
    (looks, hits)
}

#[test]
fn fire_falls_on_a_lava_cave_and_ice_on_an_ice_cave_but_not_in_town_or_elsewhere() {
    use crate::item::ShotLook;
    use crate::world::Theme;
    let mut room = Room::new(6);
    let a = join(&mut room, 1, "Ann", Class::Fighter);
    let route = room.map().route.clone();
    let mid = |theme: Theme| {
        let n = route.legs.iter().position(|t| *t == theme).expect("a leg of each cave");
        route.path[4 * (n - 1) + 2]
    };
    let (fell, hits) = under_the_sky(&mut room, a, mid(Theme::LavaCave));
    assert_eq!(fell, vec![ShotLook::Fireball]);
    assert!(hits >= 3, "a minute on a lava cave's road is hit {hits} times");
    let (fell, hits) = under_the_sky(&mut room, a, mid(Theme::IceCave));
    assert_eq!(fell, vec![ShotLook::Hailstone]);
    assert!(hits >= 3, "a minute on an ice cave's road is hit {hits} times");
    let lava_town = route.legs.iter().position(|t| *t == Theme::LavaCave).expect("a lava leg");
    assert_eq!(under_the_sky(&mut room, a, route.towns[lava_town]), (vec![], 0), "a town is safe");
    assert!(!route.legs[1].cave());
    assert_eq!(under_the_sky(&mut room, a, route.path[2]).0, vec![], "the first leg is clear");
}

/// A tab as its browser remembers it: its name, its saved hero, and the id
/// the last room gave it.
#[derive(Clone)]
struct Tab {
    name: String,
    save: CharacterSave,
    id: Option<ActorId>,
}

impl Tab {
    /// Heroes told apart by class and purse.
    fn new(i: usize) -> Tab {
        let mut save = CharacterSave::new(Class::ALL[i % Class::ALL.len()], false);
        save.pack.gold = 100 + i as u32;
        Tab {
            name: format!("P{i}"),
            save,
            id: None,
        }
    }

    fn enter(&self, room: &mut Room, conn: u64) -> ActorId {
        let hello = wire::encode(&ClientMsg::Hello {
            name: self.name.clone(),
            hero: NewHero {
                class: self.save.class,
                female: false,
            },
            save: Some(self.save.clone()),
            world: Some(WorldSave { seed: 77, reached: 0 }),
            resume: self.id,
        });
        welcomed(&room.join(ConnId(conn), &hello).expect("joins"), ConnId(conn))
    }
}

/// Brings all but the last `new` of `tabs` into a room, restarts it, and has
/// every tab join in `order`. Then every tab must be the only one in its seat, with its own hero.
fn return_after_a_restart(tabs: &[Tab], new: usize, order: &[usize]) {
    let mut before = Room::new(1);
    let mut tabs = tabs.to_vec();
    let old = tabs.len() - new;
    for (i, t) in tabs[..old].iter_mut().enumerate() {
        t.id = Some(t.enter(&mut before, i as u64));
    }
    let mut room = Room::new(2);
    let mut seats = BTreeMap::new();
    for &i in order {
        seats.insert(tabs[i].enter(&mut room, i as u64), i);
    }
    assert_eq!(seats.len(), tabs.len(), "two tabs share a seat after returning as {order:?}");
    for (id, i) in seats {
        let hero = room.save_of(id).expect("a hero");
        assert_eq!((hero.class, hero.pack.gold), (tabs[i].save.class, tabs[i].save.pack.gold), "P{i} got another hero after returning as {order:?}");
        assert_eq!(room.humans[&id].conn, Some(ConnId(i as u64)), "P{i} was put out after returning as {order:?}");
    }
}

fn orders(n: usize) -> Vec<Vec<usize>> {
    let mut all = vec![Vec::new()];
    for i in 0..n {
        all = all
            .iter()
            .flat_map(|o| {
                (0..=o.len()).map(move |at| {
                    let mut o = o.clone();
                    o.insert(at, i);
                    o
                })
            })
            .collect();
    }
    all
}

#[test]
fn players_keep_their_own_heroes_when_a_restarted_room_takes_them_back() {
    for n in [2, 3] {
        let tabs: Vec<Tab> = (0..n).map(Tab::new).collect();
        for order in orders(n) {
            return_after_a_restart(&tabs, 0, &order);
        }
    }
    // Eight return in 40,320 orders. These put every one of them in every
    // place, next to every other.
    let tabs: Vec<Tab> = (0..MAX_PLAYERS).map(Tab::new).collect();
    for step in [1, 3, 5, 7] {
        for first in 0..MAX_PLAYERS {
            let order: Vec<usize> = (0..MAX_PLAYERS).map(|i| (first + i * step) % MAX_PLAYERS).collect();
            return_after_a_restart(&tabs, 0, &order);
        }
    }
}

#[test]
fn a_second_tab_and_a_newcomer_join_a_restarted_room_as_themselves() {
    let tabs = [Tab::new(0), Tab::new(0), Tab::new(1)];
    for order in orders(3) {
        return_after_a_restart(&tabs, 0, &order);
        return_after_a_restart(&tabs, 1, &order);
    }
}

#[test]
fn an_id_from_before_players_ids_were_random_is_nobodys() {
    let mut room = Room::new(3);
    let ann = join(&mut room, 1, "Ann", Class::Fighter);
    ticks(&mut room, 20);
    for old in 1..100 {
        let tab = Tab {
            id: Some(ActorId(old)),
            ..Tab::new(1)
        };
        let id = tab.enter(&mut room, 2);
        assert!(id != ann && id.0 >= FIRST_PLAYER);
        room.frame(ConnId(2), &wire::encode(&ClientMsg::Leave)).expect("leaves");
    }
}

#[test]
fn a_tab_that_changed_its_name_does_not_take_its_old_hero_along() {
    let mut room = Room::new(4);
    let mut tab = Tab::new(0);
    let ann = tab.enter(&mut room, 1);
    room.leave(ConnId(1));
    tab.id = Some(ann);
    tab.name = "Ben".into();
    assert_ne!(tab.enter(&mut room, 2), ann);
}
