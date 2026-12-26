//! The running app: the session, the controls, the camera, the GPU, and the
//! signals the Leptos chrome reads.
//!
//! Frames are applied in the socket handler, which also pumps the 50 ms
//! input clock, so a background tab whose rAF is throttled still tracks the
//! room. rAF only draws.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use client::draw::{self, Painter};
use client::gait::Gaits;
use client::input::{Controls, Ticker};
use client::loading::Loading;
use client::music::{Intensity, Mood};
use client::packs::{self, Order, Packs};
use client::sound;
use client::ui::{self, Floater, Interact, Minimap};
use game::footwork::Fight;
use game::item::Potion;
use game::stats::Class;
use game::world::Theme;
use game::{Action, ActorId, Event, Look, Replica, Sheet, ViewState, flag};
use leptos::prelude::*;
use web_sys::HtmlCanvasElement;

use crate::audio::Audio;
use crate::collab::{Got, Session, Socket};

pub type Shared = Rc<RefCell<Play>>;

const TOAST_MS: f64 = 4000.0;
const FLOAT_MS: f64 = 1100.0;
const MAX_DPR: f64 = 2.0;
/// The HUD and minimap refresh at most this often.
const HUD_EVERY_MS: f64 = 100.0;
const BANNER_MS: f64 = 3200.0;
/// How long a system panel holds, its flicker in and fade out included.
const SYSTEM_MS: f64 = 3200.0;

pub fn now_ms() -> f64 {
    web_sys::window().and_then(|w| w.performance()).map_or(0.0, |p| p.now())
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    Connecting,
    Game,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Panel {
    None,
    Inventory,
    Party,
    Shop,
    Forge,
    Waystone,
    Help,
    Options,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub text: String,
    pub until_ms: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SkillView {
    pub key: u8,
    pub name: &'static str,
    pub cost: u16,
    /// Tenths of a second until ready.
    pub cooldown: u16,
    /// Tenths of a second the full cooldown takes, for the sweep.
    pub total: u16,
    pub affordable: bool,
    pub skill: game::stats::Skill,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MemberView {
    pub id: ActorId,
    pub name: String,
    pub class: Class,
    pub level: u8,
    pub hp: u8,
    pub downed: bool,
    pub companion: bool,
    /// A companion you lead, so you may send it home.
    pub mine: bool,
    pub you: bool,
}

/// A player in the room, from the roster.
#[derive(Clone, Debug, PartialEq)]
/// Another human in the room, for the players list.
pub struct PlayerView {
    pub id: ActorId,
    pub label: String,
    pub online: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hud {
    pub hp: u32,
    pub max_hp: u32,
    pub blood: u32,
    pub max_blood: u32,
    pub level: u8,
    pub xp: u32,
    pub xp_next: u32,
    pub points: u16,
    pub class: Class,
    pub skills: Vec<SkillView>,
    pub potions: [u16; 4],
    pub gold: u32,
    pub downed: Option<u8>,
    pub blessed: u16,
    pub poisoned: u16,
    /// A flying robe is open over you, and whether your hands are free.
    pub gliding: Option<bool>,
    pub place: String,
    pub next: Option<String>,
    /// What to do next.
    pub objective: Option<String>,
    /// You lead a party of more than yourself, or one someone asks into.
    pub is_leader: bool,
    /// You are in a party someone else leads.
    pub in_party: bool,
    pub party: Vec<MemberView>,
    /// Who asks into your party, and what they ask, in words.
    pub requests: Vec<(ActorId, String)>,
    /// The name of the party member you are running to.
    pub rushing_to: Option<String>,
    pub players: Vec<PlayerView>,
    pub in_town: bool,
    /// Heroes to hand an item to, and their names: your companions
    /// wherever they are, and others near enough.
    pub takers: Vec<(ActorId, String)>,
    /// A guardian near: its health in percent and its level.
    pub guardian: Option<(u8, u8)>,
    /// The errand under way, in a line.
    pub errand: Option<String>,
    /// The errand the town you stand in offers.
    pub offer: Option<game::errand::Errand>,
    /// A weapon in your hand, so a touch screen shows Fire.
    pub armed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FloatView {
    pub x: f64,
    pub y: f64,
    pub text: String,
    pub class: &'static str,
    pub fade: f64,
}

/// Plain copies of app state for the chrome.
#[derive(Copy, Clone, Debug)]
pub struct Ui {
    pub screen: RwSignal<Screen>,
    pub loading: RwSignal<Loading>,
    pub hud: RwSignal<Option<Hud>>,
    pub sheet: RwSignal<Option<Sheet>>,
    pub toasts: RwSignal<Vec<Toast>>,
    pub floaters: RwSignal<Vec<FloatView>>,
    pub minimap: RwSignal<Option<Minimap>>,
    pub prompt: RwSignal<Option<String>>,
    /// The control to teach now.
    pub lesson: RwSignal<Option<ui::Lesson>>,
    pub panel: RwSignal<Panel>,
    /// A clock the forge's strike bar runs on, while it is open.
    pub clock: RwSignal<f64>,
    /// The banner showing, and a count that changes with each new one so
    /// its entrance plays again.
    pub banner: RwSignal<Option<(u32, ui::Banner)>>,
    /// The system panel showing, counted as the banner is.
    pub system: RwSignal<Option<(u32, ui::SystemPanel)>>,
    /// Counts hits taken, so the edge flash replays on each.
    pub hurt: RwSignal<u32>,
    /// Whether sound effects and music play, as `Audio` keeps them.
    pub sound: RwSignal<bool>,
    pub music: RwSignal<bool>,
    /// Frames a second and triangles a frame, for the corner readout.
    pub perf: RwSignal<String>,
}

impl Ui {
    pub fn new() -> Ui {
        Ui {
            screen: RwSignal::new(Screen::Connecting),
            loading: RwSignal::new(Loading::Files(0)),
            hud: RwSignal::new(None),
            sheet: RwSignal::new(None),
            toasts: RwSignal::new(Vec::new()),
            floaters: RwSignal::new(Vec::new()),
            minimap: RwSignal::new(None),
            prompt: RwSignal::new(None),
            lesson: RwSignal::new(None),
            panel: RwSignal::new(Panel::None),
            clock: RwSignal::new(0.0),
            banner: RwSignal::new(None),
            system: RwSignal::new(None),
            hurt: RwSignal::new(0),
            sound: RwSignal::new(true),
            music: RwSignal::new(true),
            perf: RwSignal::new(String::new()),
        }
    }
}

fn set<T: PartialEq + Send + Sync + 'static>(s: RwSignal<T>, v: T) {
    if s.with_untracked(|old| *old != v) {
        s.set(v);
    }
}

#[derive(Debug)]
pub struct Play {
    pub ui: Ui,
    pub session: Session,
    pub controls: Controls,
    ticker: Ticker,
    gaits: Gaits,
    painter: Painter,
    /// Turn the controls to face your hero once it appears.
    align: bool,
    pub gpu: Option<lightrender::Gpu>,
    pub loading: Loading,
    pub canvas: Option<HtmlCanvasElement>,
    size: [u32; 2],
    toasts: Vec<Toast>,
    floaters: Vec<Floater>,
    camera: Option<lightrender::View>,
    /// The camera's eased height, and when it was.
    eye: Option<(f32, f64)>,
    /// How far the camera has sunk to a swimmer's view, 0 to 1.
    under: f32,
    /// Your hero's footwork round a beast.
    fight: Fight,
    /// Where the camera holds while your hero circles a beast, and how far
    /// it has eased there from following, 0 to 1.
    stage: (game::Vec2, f32),
    hud_at: f64,
    /// When each frame of the last second was drawn.
    frames: std::collections::VecDeque<f64>,
    /// Triangles the last frame drew.
    triangles: u64,
    banners: u32,
    banner_until: f64,
    voice: ui::SystemVoice,
    systems: u32,
    system_until: f64,
    pub audio: Audio,
    intensity: Intensity,
    /// The legs' creature packs: which are loaded, fetching, or failed.
    packs: Packs,
    /// Packs fetched since the last frame, or `None` where a fetch failed.
    fetched: Rc<RefCell<Vec<Fetched>>>,
    /// The controls this browser has used, so their lessons stay away.
    learned: Vec<ui::Lesson>,
}

/// A leg's pack as its fetch came back: its bytes, or `None` if it failed.
type Fetched = (Theme, Option<Vec<u8>>);

/// The bytes at `url`, if it answers.
async fn fetch_bytes(url: &str) -> Option<Vec<u8>> {
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;
    let window = web_sys::window()?;
    let resp: web_sys::Response = JsFuture::from(window.fetch_with_str(url)).await.ok()?.dyn_into().ok()?;
    if !resp.ok() {
        return None;
    }
    let buf = JsFuture::from(resp.array_buffer().ok()?).await.ok()?;
    Some(js_sys::Uint8Array::new(&buf).to_vec())
}

impl Play {
    pub fn new(ui: Ui, session: Session) -> Play {
        let audio = Audio::new();
        ui.sound.set(audio.sound_on());
        ui.music.set(audio.music_on());
        Play {
            ui,
            session,
            controls: Controls::default(),
            ticker: Ticker::default(),
            gaits: Gaits::default(),
            painter: Painter::default(),
            align: true,
            gpu: None,
            loading: Loading::Files(0),
            canvas: None,
            size: [0, 0],
            toasts: Vec::new(),
            floaters: Vec::new(),
            camera: None,
            eye: None,
            under: 0.0,
            fight: Fight::default(),
            stage: (game::Vec2::ZERO, 0.0),
            hud_at: f64::NEG_INFINITY,
            frames: std::collections::VecDeque::new(),
            triangles: 0,
            banners: 0,
            banner_until: 0.0,
            voice: ui::SystemVoice::default(),
            systems: 0,
            system_until: 0.0,
            audio,
            learned: crate::store::learned(),
            intensity: Intensity::default(),
            packs: Packs::default(),
            fetched: Rc::default(),
        }
    }

    fn toast(&mut self, text: String, now: f64) {
        self.toasts.push(Toast {
            text,
            until_ms: now + TOAST_MS,
        });
        if self.toasts.len() > 6 {
            self.toasts.remove(0);
        }
    }

    /// Applies one frame. False means the socket broke the protocol.
    fn on_frame(&mut self, bytes: &[u8]) -> bool {
        let now = now_ms();
        match self.session.receive(bytes, now) {
            Err(_) => return false,
            Ok(Got::Welcome) => self.align = true,
            Ok(Got::TurnedAway(why)) => {
                crate::collab::leave_notice(&client::rooms::refusal(why, &self.session.room));
                crate::collab::go_home();
                return true;
            }
            Ok(Got::Frame) => {}
        }
        let (events, notices) = match self.session.replica_mut() {
            Some(r) => (r.take_events(), r.take_notices()),
            None => (Vec::new(), Vec::new()),
        };
        for n in notices {
            self.toast(n, now);
        }
        if let Some(r) = self.session.replica() {
            self.voice.hear(&r.view(now), &events);
        }
        if !events.is_empty()
            && let Some(r) = self.session.replica()
        {
            let view = r.view(now);
            let me = view.me.map(|m| m.id);
            if events.iter().any(|e| matches!(*e, game::Event::Saved { who, .. } if Some(who) == me)) {
                crate::usage::track("town_reached");
            }
            for cue in events.iter().filter_map(|e| sound::event(&view, e)) {
                self.audio.play(cue);
            }
            self.painter.events(&view, &events, now);
            self.floaters.extend(ui::floaters(&view, &events, now));
            let lines: Vec<String> = events.iter().filter_map(|e| story(&view, e)).collect();
            let banner = ui::banner(&view, &events);
            let hurt = ui::hurt(&view, &events);
            drop(view);
            if let Some(b) = banner {
                self.banners += 1;
                self.banner_until = now + BANNER_MS;
                self.ui.banner.set(Some((self.banners, b)));
            }
            if hurt {
                self.ui.hurt.update(|n| *n = n.wrapping_add(1));
            }
            for l in lines {
                self.toast(l, now);
            }
        }
        if self.floaters.len() > 40 {
            let extra = self.floaters.len() - 40;
            self.floaters.drain(..extra);
        }
        self.pump(now);
        self.score(now);
        true
    }

    /// Keeps the music scheduled in the mood of the moment. Called on
    /// frames from the socket as well as on draws, so a background tab whose
    /// draws are throttled keeps its music.
    fn score(&mut self, now: f64) {
        let Some(raw) = self.session.replica().map(|r| Mood::of(&r.view(now))) else {
            return;
        };
        let mood = self.intensity.settle(raw, now);
        self.audio.music(mood);
    }

    pub fn set_sound(&mut self, on: bool) {
        self.audio.set_sound(on);
        self.ui.sound.set(on);
    }

    pub fn set_music(&mut self, on: bool) {
        self.audio.set_music(on);
        self.ui.music.set(on);
    }

    /// Sends every input tick that is due.
    fn pump(&mut self, now: f64) {
        for _ in 0..self.ticker.due(now) {
            let Some(r) = self.session.replica_mut() else {
                continue;
            };
            if self.align
                && let Some(me) = r.view(now).me
            {
                self.controls.set_yaw(me.body.yaw);
                self.align = false;
            }
            let (mv, yaw) = self.controls.intent();
            let attack = self.controls.take_attack();
            let (mv, yaw, attack) = self.fight.steer(&r.view(now), mv, yaw, attack);
            let skill = self.controls.take_skill();
            let jump = self.controls.take_jump();
            if let Some(f) = r.input(mv, yaw, attack, skill, jump) {
                self.session.send(&f);
            }
        }
    }

    /// Draws one animation frame.
    fn frame(&mut self, now: f64) {
        self.controls.spin(now);
        self.pump(now);
        self.score(now);
        self.fit_canvas();
        let Some(gpu) = &mut self.gpu else { return };
        let aspect = gpu.aspect();
        let Some(view) = self.session.replica().map(|r| r.view(now)) else {
            return;
        };
        // Load what has come in; fetch what the legs near need, and drop
        // what they no longer do.
        for (theme, bytes) in self.fetched.borrow_mut().drain(..) {
            let bodies = bytes.and_then(|b| gpu.load_pack(&b).ok());
            self.packs.arrived(theme, bodies, now);
        }
        if let Some(me) = view.me {
            for order in self.packs.update(&packs::wanted(&view.map.route, me.body.pos), now) {
                match order {
                    Order::Fetch { theme, url } => {
                        let inbox = self.fetched.clone();
                        leptos::task::spawn_local(async move {
                            let bytes = fetch_bytes(&url).await;
                            inbox.borrow_mut().push((theme, bytes));
                        });
                    }
                    Order::Drop(bodies) => gpu.drop_pack(&bodies),
                }
            }
        }
        self.gaits.update(view.me.iter().chain(view.others.iter()), view.map, now);
        let yaw = self.controls.intent().1;
        let cam = match view.me {
            Some(me) => {
                let dt = self.eye.map_or(0.0, |e| now - e.1);
                let eye = lightrender::scene::ease_eye(self.eye.map(|e| e.0), me.body.z, dt);
                self.eye = Some((eye, now));
                self.under = draw::ease_under(self.under, game::physics::swimming(view.map, me.body), dt);
                // While your hero circles a beast the camera holds where the
                // fight began, and eases back to following after.
                let staged = self.fight.stage(&view);
                let ease = 1.0 - (-dt / 300.0).exp() as f32;
                self.stage = (
                    staged.unwrap_or(self.stage.0),
                    self.stage.1 + (f32::from(u8::from(staged.is_some())) - self.stage.1) * ease,
                );
                let (at, k) = self.stage;
                let pivot = game::Body {
                    pos: me.body.pos + (at - me.body.pos) * k,
                    ..me.body
                };
                draw::submerge(draw::follow(pivot, eye, yaw, self.controls.look()), self.under)
            }
            None => draw::follow(game::Body::default(), 0.0, yaw, 0.0),
        };
        let camera = cam.view(aspect);
        self.painter.paint(&view, &self.gaits, yaw, now, ui::guardian(&view).is_some());
        for (id, land) in self.painter.land() {
            match land {
                Some(t) => gpu.set_terrain(id, &t),
                None => gpu.drop_terrain(id),
            }
        }
        let mut scene = self.painter.draw((now / 1000.0) as f32);
        if draw::under_water(view.map, camera.eye) {
            scene.env = draw::underwater(scene.env);
        }
        gpu.draw(&camera, &scene);
        self.triangles = gpu.triangles();
        self.frames.push_back(now);
        while self.frames.front().is_some_and(|t| now - t > 1000.0) {
            self.frames.pop_front();
        }
        self.camera = Some(camera);
    }

    fn fit_canvas(&mut self) {
        let Some(c) = &self.canvas else { return };
        let dpr = web_sys::window().map_or(1.0, |w| w.device_pixel_ratio().min(MAX_DPR));
        let w = (f64::from(c.client_width()) * dpr).round().max(1.0) as u32;
        let h = (f64::from(c.client_height()) * dpr).round().max(1.0) as u32;
        // Configuring the GPU sets the canvas to its size, so a GPU that
        // arrives after the canvas was fitted would shrink it back.
        if [c.width(), c.height()] != [w, h] {
            c.set_width(w);
            c.set_height(h);
        }
        self.size = [w, h];
        if let Some(g) = &mut self.gpu
            && g.size() != [w, h]
        {
            g.resize(w, h);
        }
    }

    pub fn act(&self, a: Action) {
        self.session.send(&Replica::act(a));
    }

    /// F: whatever is nearest to use.
    pub fn interact(&mut self) {
        let now = now_ms();
        let Some(i) = self.session.replica().and_then(|r| ui::interaction(&r.view(now))) else {
            return;
        };
        match i {
            Interact::Recruit { id, .. } => self.act(Action::Recruit(id)),
            Interact::Use { chunk, prop, .. } => self.act(Action::Use { chunk, prop }),
            Interact::Shop => self.ui.panel.set(Panel::Shop),
            Interact::Forge => self.ui.panel.set(Panel::Forge),
            Interact::Waystone => self.ui.panel.set(Panel::Waystone),
        }
    }
}

/// A line for the event feed, for events worth one.
fn story(view: &ViewState<'_>, e: &Event) -> Option<String> {
    let name = |id: ActorId| view.actor(id).map(|a| view.name_of(a));
    let mine = |id: ActorId| view.me.is_some_and(|m| m.id == id);
    match *e {
        Event::Downed { who } if mine(who) => None,
        Event::Downed { who } => {
            let a = view.actor(who)?;
            if !a.is_hero() {
                return None;
            }
            Some(format!("{} is down!", name(who)?))
        }
        Event::Revived { who } if mine(who) => Some("You are back on your feet.".into()),
        _ => None,
    }
}

fn party_view(view: &ViewState<'_>) -> Vec<MemberView> {
    let Some(p) = view.party else {
        return Vec::new();
    };
    p.members
        .iter()
        .filter_map(|id| {
            let m = view.roster.iter().find(|m| m.id == *id)?;
            let a = view.actor(*id);
            Some(MemberView {
                id: *id,
                name: m.name.clone(),
                class: m.class,
                level: m.level,
                hp: a.map_or(100, |a| a.hp),
                downed: a.is_some_and(|a| a.downed()),
                companion: m.owner.is_some(),
                mine: m.owner == Some(view.you),
                you: *id == view.you,
            })
        })
        .collect()
}

fn hud(view: &ViewState<'_>) -> Option<Hud> {
    let me = view.me?;
    let sheet = view.sheet?;
    let vit = view.vitals.unwrap_or_default();
    let skills = sheet
        .class
        .skills()
        .iter()
        .enumerate()
        .map(|(i, s)| SkillView {
            key: i as u8 + 1,
            name: s.name(),
            cost: s.cost(),
            cooldown: vit.cooldowns[i],
            total: (s.cooldown_secs() * 10.0) as u16,
            affordable: vit.blood >= u32::from(s.cost()),
            skill: *s,
        })
        .collect();
    let town = ui::in_town(view);
    let place = match town {
        Some(n) => format!("Town {}", n + 1),
        None => view
            .map
            .get(game::world::ChunkKey::of(me.body.pos))
            .map_or("The wild".into(), |c| match c.theme {
                game::world::Theme::Grassland => c.biome.name().to_string(),
                t => t.name().to_string(),
            }),
    };
    let next = ui::next_town(view).map(|(n, d, bearing)| {
        let rel = (bearing - me.body.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        let arrow = match rel {
            r if r.abs() < 0.4 => "↑",
            r if r.abs() > 2.7 => "↓",
            r if r > 0.0 => "←",
            _ => "→",
        };
        let guarded = if view.map.gate_open(n) { "" } else { ", guarded" };
        format!("Town {} {arrow} {:.0} m{guarded}", n + 1, d)
    });
    let named = |id: ActorId| view.roster.iter().find(|m| m.id == id).map(|m| m.name.clone());
    Some(Hud {
        hp: vit.hp,
        max_hp: vit.max_hp,
        blood: vit.blood,
        max_blood: vit.max_blood,
        level: sheet.level,
        xp: sheet.xp,
        xp_next: sheet.xp_next,
        points: sheet.points,
        class: sheet.class,
        skills,
        potions: Potion::ALL.map(|p| sheet.pack.potions(p)),
        gold: sheet.pack.gold,
        downed: vit.downed.filter(|_| me.flags & flag::DOWNED != 0),
        blessed: vit.blessed,
        poisoned: vit.poisoned,
        gliding: me
            .body
            .gliding
            .then(|| sheet.pack.robe().is_some_and(|l| game::physics::armed(game::physics::grip(l)))),
        place,
        objective: ui::objective(view),
        next,
        is_leader: view.party.is_some_and(|p| p.leader == view.you),
        in_party: view.party.is_some_and(|p| p.leader != view.you),
        party: party_view(view),
        requests: view
            .party
            .map(|p| {
                p.requests
                    .iter()
                    .filter_map(|r| {
                        let m = view.roster.iter().find(|m| m.id == r.who)?;
                        let how = match r.way {
                            game::Way::Run => "run",
                            game::Way::Teleport => "teleport",
                        };
                        let to = if r.to == view.you { "you".to_string() } else { named(r.to)? };
                        Some((r.who, format!("{} (lv {} {}) asks to join and {how} to {to}", m.name, m.level, m.class.name())))
                    })
                    .collect()
            })
            .unwrap_or_default(),
        rushing_to: vit.rush.and_then(named),
        errand: vit.errand.map(ui::errand_line),
        offer: vit.offer,
        players: view
            .roster
            .iter()
            .filter(|m| m.owner.is_none() && m.id != view.you)
            .map(|m| PlayerView {
                id: m.id,
                label: format!("{} · lv {}", m.name, m.level),
                online: m.online,
            })
            .collect(),
        in_town: town.is_some(),
        takers: {
            let mine = |id| view.roster.iter().any(|m| m.id == id && m.owner == Some(view.you));
            let downed = |id| view.others.iter().any(|a| a.id == id && a.downed());
            let near = view
                .others
                .iter()
                .filter(|a| matches!(a.look, Look::Hero { .. }) && !a.downed() && !mine(a.id))
                .filter(|a| a.body.pos.distance(me.body.pos) <= game::GIVE_REACH)
                .map(|a| (a.id, view.name_of(a)));
            view.roster
                .iter()
                .filter(|m| m.owner == Some(view.you) && !downed(m.id))
                .map(|m| (m.id, m.name.clone()))
                .chain(near)
                .collect()
        },
        guardian: ui::guardian(view),
        armed: matches!(me.look, Look::Hero { weapon: Some(_), .. }),
    })
}

/// `fps` frames a second, drawing `triangles` each, as the corner shows it.
fn perf_line(fps: usize, triangles: u64) -> String {
    let tris = match triangles {
        0..1_000 => triangles.to_string(),
        1_000..1_000_000 => format!("{:.1}k", triangles as f64 / 1e3),
        _ => format!("{:.2}M", triangles as f64 / 1e6),
    };
    format!("{fps} fps · {tris} triangles")
}

/// Copies app state into the chrome's signals. Call with no borrow held.
pub fn sync(sh: &Shared) {
    let now = now_ms();
    let mut guard = sh.borrow_mut();
    let p = &mut *guard;
    p.toasts.retain(|t| t.until_ms > now);
    let ui = p.ui;
    if p.banner_until < now && ui.banner.with_untracked(Option::is_some) {
        ui.banner.set(None);
    }
    if p.system_until < now {
        match p.voice.take() {
            Some(panel) => {
                p.systems += 1;
                p.system_until = now + SYSTEM_MS;
                ui.system.set(Some((p.systems, panel)));
            }
            None if ui.system.with_untracked(Option::is_some) => ui.system.set(None),
            None => {}
        }
    }
    let toasts = p.toasts.clone();
    if matches!(p.loading, Loading::Files(_)) {
        p.loading = crate::download::progress();
    }
    let loading = p.loading.clone();
    let Some(view) = p.session.replica().map(|r| r.view(now)) else {
        drop(guard);
        set(ui.screen, Screen::Connecting);
        set(ui.toasts, toasts);
        set(ui.loading, loading);
        return;
    };
    let (floats, alive) = Play::floater_pass(&p.floaters, &view, p.camera, &p.canvas, p.size, now);
    let due = now - p.hud_at >= HUD_EVERY_MS;
    let refresh = due.then(|| {
        (
            hud(&view),
            view.sheet.cloned(),
            ui::minimap(&view),
            ui::interaction(&view).map(|i| i.prompt()),
            ui::lesson(&view, &p.learned),
        )
    });
    drop(view);
    p.floaters = alive;
    let perf = due.then(|| perf_line(p.frames.len(), p.triangles));
    if due {
        p.hud_at = now;
    }
    drop(guard);
    set(ui.screen, Screen::Game);
    set(ui.toasts, toasts);
    set(ui.loading, loading);
    set(ui.floaters, floats);
    if let Some((h, sheet, map, prompt, lesson)) = refresh {
        set(ui.hud, h);
        set(ui.sheet, sheet);
        set(ui.minimap, map);
        set(ui.prompt, prompt);
        set(ui.lesson, lesson);
    }
    if let Some(perf) = perf {
        set(ui.perf, perf);
    }
    if ui.panel.get_untracked() == Panel::Forge {
        ui.clock.set(now);
    }
}

impl Play {
    /// Notes `lesson` as learned, here and in this browser, and takes it
    /// off the screen.
    pub fn learn(&mut self, lesson: ui::Lesson) {
        if !self.learned.contains(&lesson) {
            self.learned.push(lesson);
            crate::store::set_learned(&self.learned);
            if self.ui.lesson.get_untracked() == Some(lesson) {
                self.ui.lesson.set(None);
            }
        }
    }

    /// Screen positions for `floaters` this frame, and those still alive.
    fn floater_pass(
        floaters: &[Floater],
        view: &ViewState<'_>,
        camera: Option<lightrender::View>,
        canvas: &Option<HtmlCanvasElement>,
        size: [u32; 2],
        now: f64,
    ) -> (Vec<FloatView>, Vec<Floater>) {
        let alive: Vec<Floater> = floaters.iter().filter(|f| now - f.born_ms < FLOAT_MS).cloned().collect();
        let (Some(cam), Some(_)) = (camera, canvas) else {
            return (Vec::new(), alive);
        };
        let dpr = web_sys::window().map_or(1.0, |w| w.device_pixel_ratio().min(MAX_DPR));
        let mut out = Vec::new();
        for f in &alive {
            let Some(a) = ui::floater_anchor(view, f) else {
                continue;
            };
            let t = (now - f.born_ms) / FLOAT_MS;
            let tall = if matches!(a.look, Look::Beast(_)) { 1.6 } else { 2.2 };
            let head = draw::feet(a.body) + glam::Vec3::Y * (tall + t as f32 * 1.2);
            if let Some([x, y]) = cam.project(head, size) {
                out.push(FloatView {
                    x: f64::from(x) / dpr + f64::from(f.dx),
                    y: f64::from(y) / dpr,
                    text: f.text.clone(),
                    class: f.class,
                    fade: 1.0 - t,
                });
            }
        }
        (out, alive)
    }
}

/// Leaves the room for the home page.
pub fn leave_room(sh: &Shared) {
    let welcomed = {
        let mut p = sh.borrow_mut();
        let welcomed = p.session.replica().is_some();
        p.session.leave();
        welcomed
    };
    if welcomed {
        set_timeout(crate::collab::go_home, Duration::from_millis(500));
    } else {
        crate::collab::go_home();
    }
}

/// Opens a socket to the room and keeps reopening it with backoff.
pub fn connect(sh: &Shared) {
    let url = crate::collab::url(&sh.borrow().session.room);
    let w: Weak<RefCell<Play>> = Rc::downgrade(sh);
    let (w1, w2, w3) = (w.clone(), w.clone(), w);
    let socket = Socket::open(
        &url,
        Rc::new(move || {
            if let Some(sh) = w1.upgrade() {
                sh.borrow().session.opened();
            }
        }),
        Rc::new(move |bytes: Vec<u8>| {
            if let Some(sh) = w2.upgrade() {
                let ok = sh.borrow_mut().on_frame(&bytes);
                if !ok {
                    lost(&sh);
                }
            }
        }),
        Rc::new(move || {
            if let Some(sh) = w3.upgrade() {
                lost(&sh);
            }
        }),
    );
    match socket {
        Some(s) => sh.borrow_mut().session.attach(s),
        None => lost(sh),
    }
}

fn lost(sh: &Shared) {
    if sh.borrow().session.leaving {
        crate::collab::go_home();
        return;
    }
    let wait = sh.borrow_mut().session.closed();
    sync(sh);
    let sh = sh.clone();
    set_timeout(move || connect(&sh), Duration::from_millis(u64::from(wait)));
}

/// Draws every animation frame for the life of the page.
pub fn animate(sh: Shared) {
    fn tick(sh: Shared) {
        request_animation_frame(move || {
            sh.borrow_mut().frame(now_ms());
            sync(&sh);
            tick(sh);
        });
    }
    tick(sh);
}
