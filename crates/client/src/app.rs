//! The Leptos chrome around the engine's canvas: the pages where you pick a
//! hero and a room, and the room's HUD and panels.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use client::draw::{ICON_FRAMES, class_color, grade_color, icon_file};
use client::icons;
use client::input::Key;
use client::loading::Loading;
use client::rooms;
use client::ui::{self, BlipKind, FORGE_STEPS};
use game::item::{Base, Grade, Material, Potion, Slot};
use game::rooms::Listing;
use game::stats::{Attr, Class};
use game::{Action, NewHero, Ware};
use lightaudio::web::Mixer;
use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Element, KeyboardEvent, MouseEvent};

use crate::audio::APP;
use crate::collab::{self, Session};
use crate::debug;
use crate::download;
use crate::play::{self, Panel, Play, Screen, Shared, Ui, now_ms};
use crate::store;

type Sv = StoredValue<Shared, LocalStorage>;

fn css(c: [f32; 3]) -> String {
    format!("rgb({}, {}, {})", (c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8)
}

fn typing_into(e: &KeyboardEvent) -> bool {
    e.target()
        .and_then(|t| t.dyn_into::<Element>().ok())
        .is_some_and(|el| match el.tag_name().as_str() {
            // A focused switch takes no typing, so the game keeps its keys.
            "INPUT" => el.get_attribute("type").as_deref() != Some("checkbox"),
            "TEXTAREA" | "SELECT" => true,
            _ => false,
        })
}

/// A touch screen, where key lessons mean nothing.
fn coarse_pointer() -> bool {
    web_sys::window()
        .and_then(|w| w.match_media("(pointer: coarse)").ok().flatten())
        .is_some_and(|m| m.matches())
}

fn pointer_locked() -> bool {
    web_sys::window().and_then(|w| w.document()).and_then(|d| d.pointer_lock_element()).is_some()
}

fn unlock() {
    if let Some(d) = web_sys::window().and_then(|w| w.document()) {
        d.exit_pointer_lock();
    }
}

fn toggle(ui: Ui, panel: Panel) {
    let next = if ui.panel.get_untracked() == panel { Panel::None } else { panel };
    if next != Panel::None {
        unlock();
    }
    ui.panel.set(next);
}

/// The panels you can open from anywhere, in tab order: icon, title, key.
const TABS: [(Panel, &str, &str, &str); 4] = [
    (Panel::Inventory, icons::BAG, "Hero and gear", "I"),
    (Panel::Party, icons::PARTY, "Party", "P"),
    (Panel::Help, icons::HELP, "How to play", "H"),
    (Panel::Options, icons::SOUND, "Options", "O"),
];

/// Audio may only start from a gesture, so every key and press wakes it.
fn wake(sv: Sv) {
    sv.with_value(|sh| sh.borrow_mut().audio.wake());
}

fn on_key(sv: Sv, ui: Ui, e: &KeyboardEvent, down: bool) {
    if typing_into(e) {
        return;
    }
    if down {
        wake(sv);
    }
    let code = e.code();
    if down && let Some(l) = ui::Lesson::taught_by(&code) {
        sv.with_value(|sh| sh.borrow_mut().learn(l));
    }
    if let Some(k) = Key::of_code(&code) {
        e.prevent_default();
        sv.with_value(|sh| sh.borrow_mut().controls.key(k, down));
        return;
    }
    if code == "Space" {
        e.prevent_default();
        if down && !e.repeat() {
            sv.with_value(|sh| sh.borrow_mut().controls.jump());
        }
        return;
    }
    if !down || e.repeat() {
        return;
    }
    let act = |a: Action| sv.with_value(|sh| sh.borrow().act(a));
    match code.as_str() {
        "Digit1" | "Digit2" | "Digit3" => {
            let n = code.as_bytes()[5] - b'0';
            sv.with_value(|sh| sh.borrow_mut().controls.skill(n));
        }
        "KeyZ" => act(Action::Drink(Potion::Health)),
        "KeyX" => act(Action::Drink(Potion::Blood)),
        "KeyC" => act(Action::Drink(Potion::Revive)),
        "KeyV" => act(Action::Drink(Potion::Leap)),
        "KeyR" => act(Action::Respawn),
        "KeyU" => act(Action::Undo),
        "KeyF" => sv.with_value(|sh| sh.borrow_mut().interact()),
        "KeyI" | "KeyB" => toggle(ui, Panel::Inventory),
        "KeyP" => toggle(ui, Panel::Party),
        "KeyH" | "Slash" => toggle(ui, Panel::Help),
        "KeyO" => toggle(ui, Panel::Options),
        "KeyM" => sv.with_value(|sh| {
            let mut p = sh.borrow_mut();
            let on = !p.audio.music_on();
            p.set_music(on);
        }),
        "Escape" if ui.panel.get_untracked() == Panel::None => toggle(ui, Panel::Options),
        "Escape" => ui.panel.set(Panel::None),
        _ => {}
    }
}

/// A left click attacks once the mouse is locked to look; the click that
/// locks it does not.
fn on_click(sv: Sv, e: &MouseEvent, down: bool) {
    if e.button() == 0 && (!down || pointer_locked()) {
        sv.with_value(|sh| {
            let mut p = sh.borrow_mut();
            p.controls.attack(down);
            if down {
                p.learn(ui::Lesson::Fight);
            }
        });
    }
}

fn on_mouse(sv: Sv, e: &MouseEvent) {
    if !pointer_locked() && e.buttons() & 2 == 0 {
        return;
    }
    let (dx, dy) = (f64::from(e.movement_x()), f64::from(e.movement_y()));
    sv.with_value(|sh| {
        let mut p = sh.borrow_mut();
        if !p.controls.scripted() {
            p.controls.turn(dx, dy);
        }
    });
}

fn reload() {
    if let Some(w) = web_sys::window() {
        let _ = w.location().reload();
    }
}

/// A new player names themselves and picks a hero first. A shared room URL
/// then opens that room straight away; otherwise the home page does.
#[component]
pub fn App() -> impl IntoView {
    let hash = web_sys::window().and_then(|w| w.location().hash().ok()).unwrap_or_default();
    let hash_change = window_event_listener(ev::hashchange, move |_| {
        reload();
    });
    on_cleanup(move || hash_change.remove());
    let target = StoredValue::new(rooms::room_from_hash(&hash));
    let named = !store::name().trim().is_empty();
    let naming = RwSignal::new(!named);
    let entered = RwSignal::new(target.get_value().filter(|_| named));
    let done = Callback::new(move |()| {
        naming.set(false);
        entered.set(target.get_value());
    });
    move || match entered.get() {
        Some(room) => view! { <RoomView room/> }.into_any(),
        None if naming.get() => view! { <HeroForm done/> }.into_any(),
        None => view! { <Home naming entered/> }.into_any(),
    }
}

const LIST_EVERY: Duration = Duration::from_secs(3);

async fn fetch_listing() -> Option<Listing> {
    let window = web_sys::window()?;
    let resp = JsFuture::from(window.fetch_with_str(&collab::rooms_url()))
        .await
        .ok()?
        .dyn_into::<web_sys::Response>()
        .ok()?;
    if !resp.ok() {
        return None;
    }
    let text = JsFuture::from(resp.text().ok()?).await.ok()?.as_string()?;
    serde_json::from_str(&text).ok()
}

/// Puts `room`'s link in the address bar without reloading. False if the
/// browser refused.
fn push_room(room: &str) -> bool {
    web_sys::window()
        .and_then(|w| w.history().ok())
        .is_some_and(|h| h.push_state_with_url(&JsValue::NULL, "", Some(&format!("#{room}"))).is_ok())
}

fn class_blurb(c: Class) -> &'static str {
    match c {
        Class::Fighter => "Sword, axe 斧 and shield 盾. Holds the line.",
        Class::Healer => "Restores health and blood. Revives the fallen.",
        Class::Archer => "Bow, gun or machine gun. Strikes from afar.",
        Class::Mechanic => "Fights with a wrench, gathers ore and forges weapons.",
    }
}

/// What the game is, for someone arriving.
#[component]
fn Pitch() -> impl IntoView {
    view! { <p class="note" data-testid="pitch">"An endless road of towns. Gather a party, beat the guardians, forge your blade."</p> }
}

/// The sound and music switches before any room: nothing plays yet, so they
/// only keep the choice in `localStorage`, where the room's speakers read it.
#[component]
fn HomeAudio() -> impl IntoView {
    let mixer = StoredValue::new_local(Mixer::new(APP));
    let sound = RwSignal::new(mixer.with_value(Mixer::sound_on));
    let music = RwSignal::new(mixer.with_value(Mixer::music_on));
    let flip_sound = move |_| {
        let on = !sound.get_untracked();
        mixer.update_value(|m| m.set_sound(on));
        sound.set(on);
    };
    let flip_music = move |_| {
        let on = !music.get_untracked();
        mixer.update_value(|m| m.set_music(on));
        music.set(on);
    };
    view! {
        <div class="home-foot">
            <button type="button" class="quiet" data-testid="sound" aria-pressed=move || sound.get().to_string() on:click=flip_sound>
                {move || if sound.get() { "🔊 Sound on" } else { "🔇 Sound off" }}
            </button>
            <button type="button" class="quiet" data-testid="music" aria-pressed=move || music.get().to_string() on:click=flip_music>
                {move || if music.get() { "♪ Music on" } else { "♪ Music off" }}
            </button>
        </div>
    }
}

/// The first page: your name, and the hero who goes by it.
#[component]
fn HeroForm(done: Callback<()>) -> impl IntoView {
    let name = RwSignal::new(store::name());
    let (c0, f0) = store::pick();
    let class = RwSignal::new(c0);
    let female = RwSignal::new(f0);
    let blank = move || name.with(|n| n.trim().is_empty());
    // `autofocus` works only as the document loads, not on coming here from
    // the home page.
    let name_box = NodeRef::<html::Input>::new();
    Effect::new(move |_| {
        if let Some(el) = name_box.get() {
            let _ = el.focus();
        }
    });
    let saved = move || {
        let n = name.get();
        (!n.trim().is_empty()).then(|| store::hero(&n)).flatten()
    };
    view! {
        <main class="app home">
            <form class="lobby" data-testid="name-panel" on:submit=move |e| {
                e.prevent_default();
                if !blank() {
                    store::set_name(name.get_untracked().trim());
                    store::set_pick(class.get_untracked(), female.get_untracked());
                    done.run(());
                }
            }>
                <p class="eyebrow">"Light & Explore · Multiplayer"</p>
                <h1 class="ask">"What's your name?"</h1>
                <Pitch/>
                <label class="row">
                    <span class="label">"Name"</span>
                    <input
                        data-testid="name"
                        maxlength="24"
                        required
                        node_ref=name_box
                        prop:value=move || name.get()
                        on:input=move |e| name.set(event_target_value(&e))
                    />
                </label>
                {move || match saved() {
                    Some(s) => view! {
                        <p class="saved" data-testid="saved-hero">
                            {format!(
                                "Welcome back: level {} {}, {} gold, last at town {}, gates open to town {} in any room.",
                                s.level, s.class.name(), s.pack.gold, s.town + 1, s.furthest.max(s.town) + 1,
                            )}
                            <button type="button" class="small" on:click=move |_| {
                                store::forget_hero(&name.get_untracked());
                                name.set(name.get_untracked());
                            }>"Start over"</button>
                        </p>
                    }.into_any(),
                    None => view! {
                        <div>
                            <h2>"Class"</h2>
                            <div class="classes">
                                {Class::ALL.into_iter().map(|c| view! {
                                    <button
                                        type="button"
                                        class="class-card"
                                        class:on=move || class.get() == c
                                        data-testid=format!("class-{}", c.name().to_lowercase())
                                        on:click=move |_| class.set(c)
                                    >
                                        <span class="crest" style=crest_style(c)>{icon(icons::class(c))}</span>
                                        <b>{c.name()}</b>
                                        <span class="blurb">{class_blurb(c)}</span>
                                    </button>
                                }).collect_view()}
                            </div>
                            <div class="row">
                                <span class="label">"Body"</span>
                                <button type="button" class:on=move || !female.get() on:click=move |_| female.set(false)>"Man"</button>
                                <button type="button" class:on=move || female.get() on:click=move |_| female.set(true)>"Woman"</button>
                            </div>
                        </div>
                    }.into_any(),
                }}
                <button class="start wide" data-testid="continue" disabled=blank>"Continue"</button>
                <HomeAudio/>
            </form>
        </main>
    }
}

/// The home page: start a game, or join one with a seat free. Browsing opens
/// no game socket and takes no seat.
#[component]
fn Home(naming: RwSignal<bool>, entered: RwSignal<Option<String>>) -> impl IntoView {
    let listing = RwSignal::new(None::<Listing>);
    let answered = RwSignal::new(false);
    let notice = RwSignal::new(collab::take_notice());
    let asking = StoredValue::new(false);
    let refresh = move || {
        if asking.get_value() {
            return;
        }
        asking.set_value(true);
        spawn_local(async move {
            let got = fetch_listing().await;
            // The player may have entered a room, and dropped this page,
            // while the list was on its way.
            if asking.try_set_value(false).is_some() {
                return;
            }
            answered.set(true);
            listing.set(got);
        });
    };
    refresh();
    if let Ok(poll) = set_interval_with_handle(refresh, LIST_EVERY) {
        on_cleanup(move || poll.clear());
    }
    let enter = move |room: String| {
        if push_room(&room) {
            entered.set(Some(room));
        } else {
            notice.set(Some("Could not open the room. Please try again.".into()));
        }
    };
    let start = move |_| {
        if let Some(l) = listing.get_untracked() {
            enter(rooms::new_room(&l, (js_sys::Math::random() * 10_000.0) as u32));
        }
    };
    // A memo, so a poll that changes nothing leaves the buttons alone.
    let choices = Memo::new(move |_| listing.with(|l| l.as_ref().map(rooms::Choices::new)));
    let actions = move || {
        let Some(c) = choices.get() else {
            let status = if answered.get() { "Cannot reach the server. Retrying…" } else { "Finding rooms…" };
            return view! { <p class="availability" data-testid="room-count">{status}</p> }.into_any();
        };
        if c.busy() {
            return view! { <p class="availability" data-testid="room-count">"Every room is busy. Check back in a moment."</p> }.into_any();
        }
        view! {
            <div class="choices" data-testid="rooms">
                {c.start.then(|| view! {
                    <button class="start" data-testid="create" on:click=start>{c.start_label()}</button>
                })}
                {c.open.into_iter().map(|room| {
                    let label = format!("Join {}", rooms::title(&room));
                    view! {
                        <button class="join" data-testid=format!("room-{room}") on:click=move |_| enter(room.clone())>{label}</button>
                    }
                }).collect_view()}
            </div>
        }
        .into_any()
    };
    let name = store::name();
    let hero = match store::hero(&name) {
        Some(s) => format!("level {} {}", s.level, s.class.name()),
        None => format!("new {}", store::pick().0.name()),
    };
    view! {
        <main class="app home">
            <section class="lobby front" data-testid="home">
                <h1>"Light & Explore"</h1>
                <Pitch/>
                <p class="refused" role="status" data-testid="home-refused">{move || notice.get()}</p>
                {actions}
                <div class="home-foot">
                    <button class="quiet name-chip" data-testid="change-name" title="Change your name or hero" on:click=move |_| naming.set(true)>
                        {format!("Playing as {} · {hero}", name.trim())}
                    </button>
                </div>
                <HomeAudio/>
            </section>
        </main>
    }
}

/// One room: the canvas, the socket, and the HUD.
#[component]
fn RoomView(room: String) -> impl IntoView {
    let name = store::name();
    let (class, female) = store::pick();
    let ui = Ui::new();
    let sh: Shared = Rc::new(RefCell::new(Play::new(ui, Session::new(room.clone(), name, NewHero { class, female }))));
    let sv: Sv = StoredValue::new_local(sh);
    let canvas = NodeRef::<html::Canvas>::new();
    let started = StoredValue::new(false);

    Effect::new(move |_| {
        let Some(el) = canvas.get() else { return };
        if started.get_value() {
            return;
        }
        started.set_value(true);
        let sh = sv.get_value();
        sh.borrow_mut().canvas = Some(el.clone());
        let gpu_sh = sh.clone();
        spawn_local(async move {
            let loading = match download::ready().await {
                Err(e) => Loading::NoFiles(e),
                Ok(installed) => {
                    gpu_sh.borrow_mut().loading = Loading::Graphics;
                    play::sync(&gpu_sh);
                    match lightrender::Gpu::from_canvas(el, installed).await {
                        Ok(gpu) => {
                            gpu_sh.borrow_mut().gpu = Some(gpu);
                            Loading::Ready
                        }
                        Err(e) => Loading::NoGraphics(e.to_string()),
                    }
                }
            };
            gpu_sh.borrow_mut().loading = loading;
            play::sync(&gpu_sh);
        });
        play::connect(&sh);
        debug::install(&sh);
        play::animate(sh);
    });

    let keys = window_event_listener(ev::keydown, move |e| on_key(sv, ui, &e, true));
    let keys_up = window_event_listener(ev::keyup, move |e| on_key(sv, ui, &e, false));
    let blur = window_event_listener(ev::blur, move |_| {
        sv.with_value(|sh| sh.borrow_mut().controls.release_keys());
    });
    let press = window_event_listener(ev::pointerdown, move |_| wake(sv));
    // Esc frees a locked mouse before the page sees the key, so freeing it
    // with no panel open is what opens the options, as Esc does unlocked.
    // A panel's own unlock finds that panel already open. The change is
    // told to the document alone: it does not bubble to the window.
    let freed = Closure::<dyn Fn()>::new(move || {
        if !pointer_locked() && ui.screen.get_untracked() == Screen::Game && ui.panel.get_untracked() == Panel::None {
            ui.panel.set(Panel::Options);
        }
    })
    .into_js_value();
    if let Some(d) = web_sys::window().and_then(|w| w.document()) {
        d.set_onpointerlockchange(Some(freed.unchecked_ref()));
    }
    on_cleanup(move || {
        keys.remove();
        keys_up.remove();
        blur.remove();
        press.remove();
        if let Some(d) = web_sys::window().and_then(|w| w.document()) {
            d.set_onpointerlockchange(None);
        }
    });

    let lock = move |_: MouseEvent| {
        if ui.screen.get_untracked() == Screen::Game
            && ui.panel.get_untracked() == Panel::None
            && let Some(c) = canvas.get_untracked()
        {
            c.request_pointer_lock();
        }
    };

    let title = rooms::title(&room);
    let footer = title.clone();
    view! {
        <main class="app">
            <canvas
                node_ref=canvas
                class="stage"
                data-testid="stage"
                on:click=lock
                on:mousemove=move |e: MouseEvent| on_mouse(sv, &e)
                on:mousedown=move |e: MouseEvent| on_click(sv, &e, true)
                on:mouseup=move |e: MouseEvent| on_click(sv, &e, false)
                on:contextmenu=move |e: MouseEvent| e.prevent_default()
            ></canvas>
            <Floaters ui/>
            <HurtFlash ui/>
            <BannerView ui/>
            <SystemView ui/>
            {move || match ui.screen.get() {
                Screen::Connecting => view! {
                    <section class="center" data-testid="connecting">
                        {format!("Connecting to {title}…")}
                    </section>
                }.into_any(),
                Screen::Game => view! { <Hud sv ui/> }.into_any(),
            }}
            <footer class="status" data-testid="gpu-status">
                <div class="perf" data-testid="perf">{move || ui.perf.get()}</div>
                {move || format!("{footer} · GPU {}", ui.loading.with(Loading::status))}
            </footer>
        </main>
    }
}

#[component]
fn Floaters(ui: Ui) -> impl IntoView {
    view! {
        <div class="floaters">
            {move || ui.floaters.get().into_iter().map(|f| view! {
                <span
                    class=format!("float {}", f.class)
                    style=format!("left:{:.0}px;top:{:.0}px;opacity:{:.2}", f.x, f.y, f.fade.clamp(0.0, 1.0))
                >{f.text}</span>
            }).collect_view()}
        </div>
    }
}

fn pct(a: u32, b: u32) -> f64 {
    (f64::from(a) * 100.0 / f64::from(b.max(1))).clamp(0.0, 100.0)
}

fn icon(d: &'static str) -> impl IntoView + use<> {
    view! { <svg class="ico" viewBox="0 0 24 24" aria-hidden="true"><path d=d/></svg> }
}

fn crest_style(c: Class) -> String {
    format!("--tint:{}", css(class_color(c)))
}

/// A gauge in glass: health or blood, rising and falling as liquid.
#[component]
fn Orb(ui: Ui, kind: &'static str, label: &'static str, read: fn(&play::Hud) -> (u32, u32)) -> impl IntoView {
    let value = move || ui.hud.with(|h| h.as_ref().map_or((0, 1), read));
    view! {
        <div class=format!("orb {kind}") title=label>
            <div class="liquid" style=move || format!("height:{:.1}%", { let (a, b) = value(); pct(a, b) })>
                <span class="crest-wave"></span>
            </div>
            <div class="glass"></div>
            <div class="orb-text">
                <b>{move || value().0}</b>
                <span>{label}</span>
            </div>
        </div>
    }
}

#[component]
fn Hud(sv: Sv, ui: Ui) -> impl IntoView {
    let act = move |a: Action| sv.with_value(|sh| sh.borrow().act(a));
    let name = sv.with_value(|sh| sh.borrow().session.name.clone());
    let hud = move |f: fn(&play::Hud) -> String| ui.hud.with(|h| h.as_ref().map(f).unwrap_or_default());
    view! {
        <div class="hud">
            <section class="medallion" data-testid="meters">
                {move || ui.hud.with(|h| h.as_ref().map(|h| {
                    let c = h.class;
                    view! {
                        <div class="crest" style=crest_style(c) title=c.name()>
                            {icon(icons::class(c))}
                            <span class="lv">{h.level}</span>
                        </div>
                    }
                }))}
                <div class="who">
                    <b class="name">{name}</b>
                    <span class="cls">{move || hud(|h| h.class.name().to_string())}</span>
                    <div class="xp" title=move || hud(|h| format!("{} of {} experience to the next level", h.xp, h.xp_next))>
                        <span style=move || format!("width:{:.1}%", ui.hud.with(|h| h.as_ref().map_or(0.0, |h| pct(h.xp, h.xp_next))))></span>
                    </div>
                    <span class="purse">
                        {icon(icons::GOLD)}
                        {move || hud(|h| h.gold.to_string())}
                        {move || ui.hud.with(|h| h.as_ref().filter(|h| h.points > 0).map(|h| view! {
                            <button class="points" on:click=move |_| toggle(ui, Panel::Inventory)>
                                {format!("{} points to spend", h.points)}
                            </button>
                        }))}
                        {move || ui.sheet.with(|s| s.as_ref().and_then(|s| s.undo.clone())).map(|what| view! {
                            <button class="points" data-testid="undo" on:click=move |_| act(Action::Undo)>
                                {format!("Undo {what} (U)")}
                            </button>
                        })}
                        {move || ui.hud.with(|h| h.as_ref().filter(|h| h.blessed > 0).map(|_| view! {
                            <span class="blessed">"Blessed"</span>
                        }))}
                        {move || ui.hud.with(|h| h.as_ref().filter(|h| h.poisoned > 0).map(|h| view! {
                            <span class="poisoned" data-testid="poisoned">{format!("Poisoned {}s", h.poisoned)}</span>
                        }))}
                        {move || ui.hud.with(|h| h.as_ref().and_then(|h| h.gliding).map(|armed| view! {
                            <span class="gliding" data-testid="gliding">{if armed { "Gliding" } else { "Gliding, hands full" }}</span>
                        }))}
                        {move || ui.hud.with(|h| h.as_ref().and_then(|h| h.rushing_to.clone())).map(|to| view! {
                            <span class="gliding" data-testid="rushing">{format!("Running to {to}")}</span>
                        })}
                        {move || ui.hud.with(|h| h.as_ref().and_then(|h| h.errand.clone())).map(|line| view! {
                            <span class="gliding" data-testid="errand">{line}</span>
                            <button class="points" on:click=move |_| act(Action::DropErrand)>"Abandon"</button>
                        })}
                        {move || ui.hud.with(|h| h.as_ref().and_then(|h| h.offer)).map(|e| view! {
                            <button class="points" data-testid="offer" title=e.brief() on:click=move |_| act(Action::Errand)>
                                {format!("Take errand: {}", e.name())}
                            </button>
                        })}
                    </span>
                </div>
            </section>

            <section class="cartouche" data-testid="place">
                <b>{move || hud(|h| h.place.clone())}</b>
                <span>{move || hud(|h| h.next.clone().unwrap_or_default())}</span>
            </section>
            <p class="objective" data-testid="objective">{move || hud(|h| h.objective.clone().unwrap_or_default())}</p>

            {move || ui.hud.with(|h| h.as_ref().and_then(|h| h.guardian)).map(|(hp, level)| view! {
                <section class="boss" data-testid="boss">
                    <span class="boss-name">{format!("Road guardian, level {level}")}</span>
                    <div class="boss-bar"><span style=format!("width:{hp}%")></span></div>
                </section>
            })}

            {move || ui.loading.with(|l| l.notice().map(|text| (text, l.failed()))).map(|(text, failed)| view! {
                <section class="loading" data-testid="loading" role="status">
                    <p>{text}</p>
                    {failed.then(|| view! { <button on:click=move |_| reload()>"Try again"</button> })}
                </section>
            })}

            <section class="dock" data-testid="skills">
                <Orb ui kind="hp" label="Health" read=|h| (h.hp, h.max_hp)/>
                <div class="slots">
                    {(0..3usize).map(|i| view! {
                        {move || ui.hud.with(|h| h.as_ref().and_then(|h| h.skills.get(i).cloned())).map(|s| {
                            let k = s.key;
                            let cooling = s.cooldown > 0;
                            let sweep = if cooling { f32::from(s.cooldown) / f32::from(s.total.max(1)) } else { 0.0 };
                            view! {
                                <button
                                    class="slot skill"
                                    class:ready=!cooling && s.affordable
                                    class:dry=!s.affordable
                                    style=format!("--sweep:{:.3}", sweep.min(1.0))
                                    title=format!("{}: costs {} blood", s.name, s.cost)
                                    on:click=move |_| sv.with_value(|sh| sh.borrow_mut().controls.skill(k))
                                >
                                    {icon(icons::skill(s.skill))}
                                    <span class="key">{k}</span>
                                    <span class="cost">{s.cost}</span>
                                    {cooling.then(|| view! { <span class="cd">{format!("{:.0}", (f32::from(s.cooldown) / 10.0).ceil())}</span> })}
                                    <span class="tip">{s.name}</span>
                                </button>
                            }
                        })}
                    }).collect_view()}
                    <span class="sep"></span>
                    {Potion::ALL.into_iter().zip(["Z", "X", "C", "V"]).enumerate().map(|(i, (p, key))| {
                        let n = move || ui.hud.with(|h| h.as_ref().map_or(0, |h| h.potions[i]));
                        view! {
                            <button class=format!("slot potion p{i}") class:empty=move || n() == 0
                                title=p.name() on:click=move |_| act(Action::Drink(p))>
                                {icon(icons::potion(p))}
                                <span class="key">{key}</span>
                                <span class="count">{n}</span>
                                <span class="tip">{p.name()}</span>
                            </button>
                        }
                    }).collect_view()}
                </div>
                <Orb ui kind="blood" label="Blood" read=|h| (h.blood, h.max_blood)/>
            </section>

            {move || (coarse_pointer() && ui.hud.with(|h| h.as_ref().is_some_and(|h| h.armed && h.downed.is_none()))).then(|| {
                let hold = move |down: bool| sv.with_value(|sh| {
                    let mut p = sh.borrow_mut();
                    p.controls.attack(down);
                    if down {
                        p.learn(ui::Lesson::Fight);
                    }
                });
                view! {
                    <button class="fire" data-testid="fire"
                        on:pointerdown=move |e| { e.prevent_default(); hold(true) }
                        on:pointerup=move |_| hold(false)
                        on:pointercancel=move |_| hold(false)
                        on:pointerleave=move |_| hold(false)
                    >"Fire"</button>
                }
            })}

            <p class="prompt" data-testid="prompt">{move || ui.prompt.get()}</p>
            {move || ui.lesson.get().filter(|_| !coarse_pointer()).map(|l| view! {
                <p class="lesson" data-testid="lesson">
                    {l.keys().iter().map(|k| view! { <kbd>{*k}</kbd> }).collect_view()}
                    <span>{l.text()}</span>
                </p>
            })}

            {move || ui.hud.with(|h| h.as_ref().and_then(|h| h.downed)).map(|secs| view! {
                <section class="downed" data-testid="downed">
                    <h2>"You have fallen"</h2>
                    <p>{format!("An ally can revive you for {secs} more seconds.")}</p>
                    <button on:click=move |_| act(Action::Respawn)>"Return to town (R)"</button>
                </section>
            })}

            {move || ui.hud.with(|h| h.as_ref().filter(|h| h.party.len() > 1).map(|h| view! {
                <section class="party-mini">
                    {h.party.iter().filter(|m| !m.you).map(|m| view! {
                        <div class="pm" class:down=m.downed>
                            <span class="crest small" style=crest_style(m.class)>{icon(icons::class(m.class))}</span>
                            <span class="pm-name">{m.name.clone()}</span>
                            <span class="pm-bar"><span style=format!("width:{}%", m.hp)></span></span>
                        </div>
                    }).collect_view()}
                </section>
            }))}

            {move || ui.hud.with(|h| h.as_ref().filter(|h| h.is_leader && !h.requests.is_empty()).map(|h| view! {
                <section class="requests" data-testid="requests">
                    {h.requests.iter().map(|(id, label)| {
                        let id = *id;
                        view! {
                            <div class="request">
                                <span>{label.clone()}</span>
                                <button class="yes" data-testid="accept" on:click=move |_| act(Action::Decide { who: id, accept: true })>"Accept"</button>
                                <button on:click=move |_| act(Action::Decide { who: id, accept: false })>"Decline"</button>
                            </div>
                        }
                    }).collect_view()}
                </section>
            }))}

            <Minimap ui/>
            <Players sv ui/>
            <nav class="menu">
                {TABS.map(|(panel, ico, title, key)| view! {
                    <button title=format!("{title} ({key})") on:click=move |_| toggle(ui, panel)>{icon(ico)}<span class="key">{key}</span></button>
                }).into_iter().collect_view()}
            </nav>
            <ul class="toasts" data-testid="toasts">
                {move || ui.toasts.get().into_iter().map(|t| view! { <li>{t.text}</li> }).collect_view()}
            </ul>
        </div>
        {move || match ui.panel.get() {
            Panel::None => ().into_any(),
            Panel::Inventory => view! { <Inventory sv ui/> }.into_any(),
            Panel::Party => view! { <PartyPanel sv ui/> }.into_any(),
            Panel::Shop => view! { <Shop sv ui/> }.into_any(),
            Panel::Forge => view! { <Forge sv ui/> }.into_any(),
            Panel::Waystone => view! { <Waystone sv ui/> }.into_any(),
            Panel::Help => view! { <Help ui/> }.into_any(),
            Panel::Options => view! { <Options sv ui/> }.into_any(),
        }}
    }
}

/// The stamp that marks a level, a town, or a fallen guardian.
#[component]
fn BannerView(ui: Ui) -> impl IntoView {
    move || {
        ui.banner.get().map(|(n, b)| {
            view! {
                <section class=format!("banner {}", b.tone) data-n=n data-testid="banner">
                    <h1>{b.title}</h1>
                    {(!b.sub.is_empty()).then(|| view! { <p>{b.sub}</p> })}
                </section>
            }
        })
    }
}

/// The game system speaking, on a holographic panel beside your hero.
#[component]
fn SystemView(ui: Ui) -> impl IntoView {
    move || {
        ui.system.get().map(|(n, s)| {
            view! {
                <section class="system" data-n=n data-testid="system" role="status">
                    <span class="system-label">"系统 · SYSTEM"</span>
                    <h2>{s.title}</h2>
                    <p>{s.body}</p>
                </section>
            }
        })
    }
}

/// A red edge that flashes as you are hit.
#[component]
fn HurtFlash(ui: Ui) -> impl IntoView {
    move || {
        let n = ui.hurt.get();
        (n > 0).then(|| view! { <div class="hurt" data-n=n></div> })
    }
}

#[component]
fn Minimap(ui: Ui) -> impl IntoView {
    let r = 80.0_f32;
    view! {
        <svg class="minimap" viewBox="-90 -90 180 180" data-testid="minimap">
            <circle r="86" class="mm-rim"/>
            <circle r="80" class="mm-bg"/>
            {move || ui.minimap.get().map(|m| {
                let heading = -m.heading.to_degrees() + 180.0;
                view! {
                    <g clip-path="circle(80px)">
                        {m.roads.iter().map(|s| view! {
                            <line x1=s[0] * r y1=s[1] * r x2=s[2] * r y2=s[3] * r class="mm-road"/>
                        }).collect_view()}
                        {m.blips.iter().map(|b| {
                            let (cls, size) = match b.kind {
                                BlipKind::Me => ("mm-me", 0.0),
                                BlipKind::Ally => ("mm-ally", 3.5),
                                BlipKind::Bot => ("mm-bot", 3.0),
                                BlipKind::Beast => ("mm-beast", 2.2),
                                BlipKind::Guardian => ("mm-guardian", 5.0),
                                BlipKind::Town => ("mm-town", 7.0),
                                BlipKind::Site => ("mm-site", 2.6),
                                BlipKind::Loot => ("mm-loot", 1.8),
                            };
                            let (x, y) = (b.x * r, b.y * r);
                            if b.kind == BlipKind::Me {
                                view! {
                                    <polygon points="0,-7 5,6 0,3 -5,6" class=cls
                                        transform=format!("rotate({heading:.0})")/>
                                }.into_any()
                            } else {
                                view! { <circle cx=x cy=y r=size class=cls/> }.into_any()
                            }
                        }).collect_view()}
                    </g>
                }
            })}
            <text x="0" y="-70" class="mm-n">"N"</text>
        </svg>
    }
}

#[component]
fn Pane(ui: Ui, title: String, children: Children) -> impl IntoView {
    view! {
        <section class="pane" data-testid="panel">
            <svg class="crest-top" viewBox="0 0 240 40" aria-hidden="true">
                <path d="M0 6h70l14 10h72l14-10h70M60 2h44l16 22 16-22h44M96 16l24 20 24-20M108 16l12 10 12-10"/>
            </svg>
            <svg class="crest-bottom" viewBox="0 0 240 40" aria-hidden="true">
                <path d="M0 6h70l14 10h72l14-10h70M60 2h44l16 22 16-22h44M96 16l24 20 24-20M108 16l12 10 12-10"/>
            </svg>
            {["tl", "tr", "bl", "br"].map(|c| view! {
                <svg class=format!("corner {c}") viewBox="0 0 48 48" aria-hidden="true">
                    <path d="M2 46V12L12 2h34M8 40V16l8-8h24M2 24h6M24 2v6"/>
                </svg>
            }).into_iter().collect_view()}
            <header>
                <h2>{title}</h2>
                <nav class="tabs">
                    {TABS.map(|(panel, ico, title, key)| view! {
                        <button title=format!("{title} ({key})") class:on=move || ui.panel.get() == panel
                            on:click=move |_| ui.panel.set(panel)>{icon(ico)}</button>
                    }).into_iter().collect_view()}
                </nav>
                <button class="close" title="Close (Esc)" on:click=move |_| ui.panel.set(Panel::None)>"×"</button>
            </header>
            <div class="pane-body">{children()}</div>
        </section>
    }
}

fn grade_style(g: Grade) -> String {
    format!("--grade:{}", css(grade_color(g)))
}

/// How long an item's icon takes to turn once round.
const TURN_MS: f64 = 6000.0;

/// A square holding an item, tinted by its grade, the item itself turning
/// round in it.
fn tile(item: &game::item::Item, picked: bool) -> impl IntoView + use<> {
    // Set by the clock, so a tile drawn afresh turns on from where the old
    // one was, and offset per item, so a bag of them do not turn in step.
    let phase = (item.base as u32 * 7 + u32::from(item.level) * 5) % ICON_FRAMES;
    let at = (js_sys::Date::now() + f64::from(phase) * TURN_MS / f64::from(ICON_FRAMES)) % TURN_MS;
    let turn = format!(
        "background-image:url(icons/{});--frames:{ICON_FRAMES};animation-duration:{TURN_MS}ms;animation-delay:-{at:.0}ms",
        icon_file(item.base, item.grade)
    );
    view! {
        <span class="tile" class:picked=picked style=grade_style(item.grade) title=ui::item_title(item)>
            <span class="turn" style=turn></span>
            <span class="tile-lv">{item.level}</span>
        </span>
    }
}

/// What the Hero panel has picked out.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Pick {
    Pack(u8),
    Worn(Slot),
}

#[component]
fn Inventory(sv: Sv, ui: Ui) -> impl IntoView {
    let act = move |a: Action| sv.with_value(|sh| sh.borrow().act(a));
    let pick = RwSignal::new(None::<Pick>);
    view! {
        <Pane ui title="Hero".into()>
            {move || ui.sheet.get().map(|s| {
                let in_town = ui.hud.get_untracked().is_some_and(|h| h.in_town);
                let takers = ui.hud.get_untracked().map(|h| h.takers).unwrap_or_default();
                let (level, class) = (s.level, s.class);
                let picked = pick.get();
                let chosen = match picked {
                    Some(Pick::Pack(i)) => s.pack.items.get(usize::from(i)).cloned(),
                    Some(Pick::Worn(slot)) => s.gear.get(slot).cloned(),
                    None => None,
                };
                view! {
                    <div class="hero">
                        <div class="bag">
                            {(0..usize::from(s.slots).max(s.pack.items.len())).map(|i| {
                                let i8 = i as u8;
                                match s.pack.items.get(i) {
                                    Some(item) => {
                                        let on = picked == Some(Pick::Pack(i8));
                                        view! {
                                            <button class="cell" data-testid="pack-item"
                                                on:click=move |_| pick.set(Some(Pick::Pack(i8)))>
                                                {tile(item, on)}
                                                <span class="drop" role="button" title="Drop"
                                                    on:click=move |e: MouseEvent| {
                                                        e.stop_propagation();
                                                        act(Action::Discard(i8));
                                                        pick.set(None);
                                                    }>"×"</span>
                                            </button>
                                        }.into_any()
                                    }
                                    None => view! { <span class="cell empty"></span> }.into_any(),
                                }
                            }).collect_view()}
                        </div>

                        <div class="mid">
                            <div class="gear">
                                {Slot::ALL.into_iter().map(|slot| {
                                    let item = s.gear.get(slot).cloned();
                                    let on = picked == Some(Pick::Worn(slot));
                                    view! {
                                        <button class="worn" title=ui::slot_label(Some(slot))
                                            on:click=move |_| pick.set(Some(Pick::Worn(slot)))>
                                            {match item {
                                                Some(i) => tile(&i, on).into_any(),
                                                None => view! { <span class="tile ghost">{icon(icons::slot(slot))}</span> }.into_any(),
                                            }}
                                        </button>
                                    }
                                }).collect_view()}
                            </div>
                            {match (chosen, picked) {
                                (Some(item), Some(p)) => {
                                    let why = ui::wearable(&item, class, level).err();
                                    let value = item.value();
                                    view! {
                                        <article class="card" style=grade_style(item.grade)>
                                            <header>
                                                {tile(&item, false)}
                                                <div>
                                                    <b>{item.name()}</b>
                                                    <span>{format!("{}, level {}", ui::slot_label(item.base.slot()), item.level)}</span>
                                                </div>
                                            </header>
                                            <ul>{ui::item_lines(&item).into_iter().map(|l| view! { <li>{l}</li> }).collect_view()}</ul>
                                            {why.clone().map(|w| view! { <p class="warn">{w}</p> })}
                                            <div class="actions">
                                                {match p {
                                                    Pick::Pack(i) => view! {
                                                        <button class="yes" disabled=why.is_some()
                                                            on:click=move |_| { act(Action::Equip(i)); pick.set(None); }>"Wear"</button>
                                                        {in_town.then(|| view! {
                                                            <button on:click=move |_| { act(Action::Sell(i)); pick.set(None); }>{format!("Sell for {value}")}</button>
                                                        })}
                                                        {takers.iter().cloned().map(|(to, name)| view! {
                                                            <button data-testid="give"
                                                                on:click=move |_| { act(Action::Give { item: i, to }); pick.set(None); }>{format!("Give to {name}")}</button>
                                                        }).collect_view()}
                                                        <button on:click=move |_| { act(Action::Discard(i)); pick.set(None); }>"Drop"</button>
                                                    }.into_any(),
                                                    Pick::Worn(slot) => view! {
                                                        <button on:click=move |_| { act(Action::Unequip(slot)); pick.set(None); }>"Take off"</button>
                                                    }.into_any(),
                                                }}
                                            </div>
                                        </article>
                                    }.into_any()
                                }
                                _ => view! { <p class="card hint">"Pick an item to see what it does."</p> }.into_any(),
                            }}
                            <div class="card">
                                <h3>"Materials"</h3>
                                <div class="chips">
                                    {
                                        let have: Vec<_> = s.pack.materials.iter().filter(|(_, n)| **n > 0).map(|(m, n)| (*m, *n)).collect();
                                        if have.is_empty() {
                                            view! { <span class="note">"Mechanics mine ore and chop wood for these."</span> }.into_any()
                                        } else {
                                            have.into_iter().map(|(m, n)| view! {
                                                <span class="chip"><i style=format!("background:{}", css(client::draw::ore_color(m)))></i>{format!("{} {n}", m.name())}</span>
                                            }).collect_view().into_any()
                                        }
                                    }
                                </div>
                            </div>
                        </div>

                        <div class="side">
                            <h3>{if s.points > 0 { format!("Attributes, {} points to spend", s.points) } else { "Attributes".into() }}</h3>
                            {Attr::ALL.into_iter().map(|a| view! {
                                <div class="line">
                                    <span>{a.name()}</span>
                                    <b>{s.derived.attrs.get(a)}</b>
                                    {(s.points > 0).then(|| view! {
                                        <button class="plus" title=format!("Raise {}", a.name()) on:click=move |_| act(Action::Spend(a))>"+"</button>
                                    })}
                                </div>
                            }).collect_view()}
                            <h3>"Stats"</h3>
                            {ui::stat_lines(&s.derived).into_iter().map(|(k, v)| view! {
                                <div class="line"><span>{k}</span><b>{v}</b></div>
                            }).collect_view()}
                        </div>

                        <footer class="hero-foot">
                            <span>{format!("Level {}", s.level)}</span>
                            <div class="meter" title=format!("{} of {} experience to the next level", s.xp, s.xp_next)>
                                <span style=format!("width:{:.1}%", pct(s.xp, s.xp_next))></span>
                            </div>
                            <span>{format!("Backpack {} / {}", s.pack.items.len(), s.slots)}</span>
                        </footer>
                    </div>
                }
            })}
        </Pane>
    }
}

/// Every player in the room, under the minimap. Another one, clicked,
/// offers to chat, or to run or teleport there once its leader says yes.
#[component]
fn Players(sv: Sv, ui: Ui) -> impl IntoView {
    let act = move |a: Action| sv.with_value(|sh| sh.borrow().act(a));
    let open = RwSignal::new(None::<game::ActorId>);
    let shown = RwSignal::new(false);
    let count = move || ui.hud.with(|h| h.as_ref().map_or(0, |h| h.players.len()));
    view! {
        <section class="players" data-testid="players" class:hidden=move || count() == 0>
            <button class="players-toggle" data-testid="players-toggle" class:on=move || shown.get()
                on:click=move |_| shown.update(|s| *s = !*s)>
                {move || format!("Players ({})", count())}
            </button>
            {move || shown.get().then(|| ui.hud.with(|h| h.as_ref().map(|h| view! { <div class="players-list">{h.players.iter().map(|p| {
                let id = p.id;
                view! {
                    <div class="player" class:away=!p.online>
                        <button class="player-name" disabled=!p.online title=p.label.clone()
                            on:click=move |_| open.update(|o| *o = if *o == Some(id) { None } else { Some(id) })>
                            {p.label.clone()}
                        </button>
                        {move || (open.get() == Some(id)).then(|| {
                            let go = move |way| { act(Action::Ask { to: id, way }); open.set(None); };
                            view! {
                                <div class="player-menu" data-testid="player-menu">
                                    <button disabled title="Coming soon">"Chat"</button>
                                    <button data-testid="run" title="Ask to join, then run there at ten times your pace"
                                        on:click=move |_| go(game::Way::Run)>"Run"</button>
                                    <button data-testid="teleport" title="Ask to join, then appear beside them"
                                        on:click=move |_| go(game::Way::Teleport)>"Teleport"</button>
                                </div>
                            }
                        })}
                    </div>
                }
            }).collect_view()}</div> })))}
        </section>
    }
}

/// Copies the room's link, for sending to friends.
#[component]
fn Invite() -> impl IntoView {
    let link = web_sys::window().and_then(|w| w.location().href().ok()).unwrap_or_default();
    let share = link.clone();
    let copied = RwSignal::new(None);
    view! {
        <div class="row invite" data-testid="invite">
            <button data-testid="copy-invite" on:click=move |_| copy_link(&link, copied)>
                {move || match copied.get() {
                    None => "Copy invite link",
                    Some(true) => "Link copied! Send it to friends",
                    Some(false) => "Copy the address bar to invite friends",
                }}
            </button>
            <span class="note share">{share}</span>
        </div>
    }
}

/// Puts the room's link on the clipboard and says whether it worked, for
/// two seconds. Pages served over plain http on a LAN have no clipboard,
/// so the button sends friends to the address bar instead of claiming a copy.
fn copy_link(link: &str, copied: RwSignal<Option<bool>>) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let navigator = window.navigator();
    let has_clipboard = js_sys::Reflect::get(&navigator, &"clipboard".into()).is_ok_and(|c| !c.is_undefined());
    if !has_clipboard {
        copied.set(Some(false));
        return;
    }
    let written = navigator.clipboard().write_text(link);
    spawn_local(async move {
        let ok = JsFuture::from(written).await.is_ok();
        copied.try_set(Some(ok));
        set_timeout(
            move || {
                copied.try_set(None);
            },
            Duration::from_secs(2),
        );
    });
}

#[component]
fn PartyPanel(sv: Sv, ui: Ui) -> impl IntoView {
    let act = move |a: Action| sv.with_value(|sh| sh.borrow().act(a));
    view! {
        <Pane ui title="Party".into()>
            <Invite/>
            {move || ui.hud.get().map(|h| {
                let lead_is_me = h.party.first().is_some_and(|m| m.you);
                view! {
                    <h3>"Your party"</h3>
                    <ul class="plain">
                        {h.party.iter().map(|m| {
                            let id = m.id;
                            let kick = h.is_leader && !m.you && !m.companion;
                            let dismiss = m.mine;
                            view! {
                                <li class="row">
                                    <span class="swatch" style=format!("background:{}", css(class_color(m.class)))></span>
                                    <span>{format!("{} · lv {} {}{}", m.name, m.level, m.class.name(),
                                        if m.you { " (you)" } else if m.companion { " · companion" } else { "" })}</span>
                                    {kick.then(|| view! { <button class="small" on:click=move |_| act(Action::Kick(id))>"Kick"</button> })}
                                    {dismiss.then(|| view! { <button class="small" on:click=move |_| act(Action::Dismiss(id))>"Send home"</button> })}
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                    {h.in_party.then(|| view! { <button on:click=move |_| act(Action::LeaveParty)>"Leave the party"</button> })}
                    <p class="note">"Click a player in the corner list to run or teleport to them. Their party's leader lets you in."</p>
                    <p class="note">{if lead_is_me {
                        "Find heroes in towns and the wild and press F to ask them to join you."
                    } else { "" }}</p>
                }
            })}
        </Pane>
    }
}

#[component]
fn Shop(sv: Sv, ui: Ui) -> impl IntoView {
    let act = move |a: Action| sv.with_value(|sh| sh.borrow().act(a));
    view! {
        <Pane ui title="Merchant".into()>
            {move || ui.sheet.get().map(|s| {
                let class = s.class;
                view! {
                    <p class="note">{format!("You have {} gold. Sell items from your Hero panel (I).", s.pack.gold)}</p>
                    <h3>"Potions"</h3>
                    {Potion::ALL.into_iter().map(|p| view! {
                        <div class="row">
                            <span class="label wide">{p.name()}</span>
                            <span class="note">{format!("{} gold · have {}", p.price(), s.pack.potions(p))}</span>
                            <button class="small" on:click=move |_| act(Action::Buy(Ware::Potion(p)))>"Buy"</button>
                        </div>
                    }).collect_view()}
                    <h3>"Gear"</h3>
                    {Base::ALL.into_iter().filter(|b| b.made() && b.usable_by(class) && !b.recipe().mechanic_only).map(|b| view! {
                        <div class="row">
                            <span class="label wide">{b.name()}</span>
                            <span class="note">{ui::slot_label(b.slot())}</span>
                            <button class="small" on:click=move |_| act(Action::Buy(Ware::Item(b)))>"Buy"</button>
                        </div>
                    }).collect_view()}
                }
            })}
        </Pane>
    }
}

#[component]
fn Waystone(sv: Sv, ui: Ui) -> impl IntoView {
    let travel = move |to: u16| {
        sv.with_value(|sh| sh.borrow().act(Action::Travel(to)));
        ui.panel.set(Panel::None);
    };
    let retrain = move |c: Class| sv.with_value(|sh| sh.borrow().act(Action::Retrain(c)));
    let take = move || sv.with_value(|sh| sh.borrow().act(Action::Errand));
    let stops = sv.with_value(|sh| sh.borrow().session.replica().map(|r| ui::destinations(&r.view(now_ms()))).unwrap_or_default());
    view! {
        <Pane ui title="Waystone".into()>
            {stops.is_empty().then(|| view! { <p class="note">"No other town's gate stands open yet."</p> })}
            {stops.into_iter().map(|(to, d)| view! {
                <div class="row">
                    <span class="label wide">{format!("Town {}", to + 1)}</span>
                    <span class="note">{format!("{d:.0} m away")}</span>
                    <button class="small" on:click=move |_| travel(to)>"Travel"</button>
                </div>
            }).collect_view()}
            {move || ui.hud.with(|h| h.as_ref().and_then(|h| h.offer)).map(|e| view! {
                <h3>{format!("Errand: {}", e.name())}</h3>
                <div class="row">
                    <p class="note">{e.brief()}</p>
                    <button class="small" on:click=move |_| take()>"Take"</button>
                </div>
            })}
            <h3>"Change class"</h3>
            <p class="note">"Keep your level. Your attributes start over and every earned point comes back to spend. Gear your new class can't use goes to your pack."</p>
            {move || ui.sheet.get().map(|s| Class::ALL.into_iter().filter(|&c| c != s.class).map(|c| view! {
                <div class="row">
                    <span class="crest small" style=crest_style(c)>{icon(icons::class(c))}</span>
                    <span class="label wide">{c.name()}</span>
                    <button class="small" on:click=move |_| retrain(c)>"Become"</button>
                </div>
            }).collect_view())}
        </Pane>
    }
}

#[component]
fn Forge(sv: Sv, ui: Ui) -> impl IntoView {
    let act = move |a: Action| sv.with_value(|sh| sh.borrow().act(a));
    let base = RwSignal::new(Base::Sword);
    let material = RwSignal::new(Material::PigIron);
    let strikes = RwSignal::new(Vec::<u8>::new());
    let started = RwSignal::new(None::<f64>);
    let begin = move || {
        strikes.set(Vec::new());
        started.set(Some(now_ms()));
    };
    let strike = move || {
        let Some(t0) = started.get_untracked() else {
            return;
        };
        let step = strikes.with_untracked(Vec::len);
        let score = ui::strike_score(ui::strike_pos(step, now_ms() - t0));
        strikes.update(|s| s.push(score));
        if step + 1 == 3 {
            let t = strikes.get_untracked();
            started.set(None);
            sv.with_value(|sh| {
                sh.borrow().act(Action::Forge {
                    base: base.get_untracked(),
                    material: material.get_untracked(),
                    timing: [t[0], t[1], t[2]],
                })
            });
        } else {
            started.set(Some(now_ms()));
        }
    };
    view! {
        <Pane ui title="Anvil 锻造".into()>
            {move || ui.sheet.get().map(|s| {
                if s.class != Class::Mechanic {
                    return view! { <p>"Only a mechanic can forge. The smith nods at your gear and goes back to work."</p> }.into_any();
                }
                let cost = base.get().recipe().cost(material.get());
                let short = cost.short(&s.pack);
                view! {
                    <div class="row">
                        <span class="label">"Make"</span>
                        <select on:change=move |e| {
                            let v = event_target_value(&e);
                            if let Some(b) = Base::ALL.into_iter().find(|b| b.name() == v) { base.set(b); }
                        }>
                            {Base::ALL.into_iter().filter(|b| b.made()).map(|b| view! {
                                <option value=b.name() selected=move || base.get() == b>
                                    {ui::recipe_label(b)}
                                </option>
                            }).collect_view()}
                        </select>
                    </div>
                    <div class="row">
                        <span class="label">"From"</span>
                        <select on:change=move |e| {
                            let v = event_target_value(&e);
                            if let Some(m) = Material::ALL.into_iter().find(|m| m.name() == v) { material.set(m); }
                        }>
                            {Material::ALL.into_iter().map(|m| view! {
                                <option value=m.name() selected=move || material.get() == m>
                                    {format!("{} ×{}", m.name(), s.pack.material(m))}
                                </option>
                            }).collect_view()}
                        </select>
                    </div>
                    <p class="note">{format!("Needs {}.", cost.lines().join(", "))}
                        {short.map(|(m, n)| format!(" You have {} of {n} {}.", s.pack.material(m), m.name()))}</p>
                    {move || match started.get() {
                        None => view! {
                            <div>
                                <button class="start" disabled=short.is_some() on:click=move |_| begin()>"Fire the forge"</button>
                                {move || {
                                    let s = strikes.get();
                                    (s.len() == 3).then(|| view! {
                                        <p class="note">{format!("Strikes: {} / {} / {}", s[0], s[1], s[2])}</p>
                                    })
                                }}
                            </div>
                        }.into_any(),
                        Some(t0) => {
                            let step = strikes.with(Vec::len).min(2);
                            let (title, hint) = FORGE_STEPS[step];
                            view! {
                                <div class="forge">
                                    <h3>{format!("{}/3 {title}", step + 1)}</h3>
                                    <p class="note">{hint}</p>
                                    <div class="strike-track">
                                        <span class="sweet"></span>
                                        <span class="marker" style=move || {
                                            let pos = ui::strike_pos(step, ui.clock.get() - t0);
                                            format!("left:{:.1}%", pos * 100.0)
                                        }></span>
                                    </div>
                                    <button class="start" data-testid="strike" on:click=move |_| strike()>"Strike!"</button>
                                </div>
                            }.into_any()
                        }
                    }}
                    <p class="note">{format!(
                        "Grades: {}. Better timing, Dexterity and Spirit make finer work. Divine work takes black iron or dark crystal and a flawless hand.",
                        Grade::ALL.map(|g| g.name()).join(" · ")
                    )}</p>
                    <h3>"Enhance 强化"</h3>
                    {
                        let weapons = ui::weapons(&s);
                        if weapons.is_empty() {
                            view! { <p class="note">"Bring a weapon to the anvil to enhance it."</p> }.into_any()
                        } else {
                            weapons.into_iter().map(|(at, item)| {
                                let cost = item.enhancement();
                                let detail = match &cost {
                                    Some(c) => format!("{} · {}", ui::enhance_delta(&item), c.lines().join(", ")),
                                    None => format!("At its peak, +{}.", game::item::MAX_PLUS),
                                };
                                let button = cost.map(|c| {
                                    let short = !s.pack.affords(&c);
                                    view! {
                                        <button class="small" data-testid="enhance" disabled=short
                                            on:click=move |_| act(Action::Enhance(at))>{format!("+{}", item.plus + 1)}</button>
                                    }
                                });
                                view! {
                                    <div class="row">
                                        <span class="label wide">{item.name()}</span>
                                        <span class="note">{detail}</span>
                                        {button}
                                    </div>
                                }
                            }).collect_view().into_any()
                        }
                    }
                    <p class="note">{format!("Each plus adds 12% to a weapon's own stats, up to +{}. Past +5 it takes black iron and dark crystal. Nothing breaks.", game::item::MAX_PLUS)}</p>
                }.into_any()
            })}
        </Pane>
    }
}

#[component]
fn Help(ui: Ui) -> impl IntoView {
    view! {
        <Pane ui title="How to play".into()>
            <ul class="plain help">
                <li><b>"W/S"</b>" walk, "<b>"A/D"</b>" or "<b>"←/→"</b>" turn, "<b>"Q/E"</b>" step sideways. Click the world to steer with the mouse (Esc frees it). Wind fire wheels, worn on the feet, roll two and a half times as fast, though no faster up a cliff or through water."</li>
                <li><b>"Space"</b>" jump. Ground too steep to walk is climbed, slowly; climbing picks, sold by merchants and worn on the hands, climb more than twice as fast. A fall from higher than 4 m hurts, and a long one can down you."</li>
                <li><b>"Click"</b>" attack. "<b>"1 2 3"</b>" skills, paid in blood, which refills over time."</li>
                <li><b>"Z X C V"</b>" drink health, blood, revive, leap. A revive draught saves the nearest fallen ally; a leap draught makes you jump about three times as high for 30 s."</li>
                <li><b>"U"</b>" undo your last equip, unequip, discard, sale, purchase, spent point, or health or blood draught, until anything else changes your gear or purse."</li>
                <li><b>"F"</b>" use what's nearby: chests, ore, shrines, merchants, anvils, waystones, and wandering heroes who may join you."</li>
                <li><b>"I"</b>" your hero and gear, "<b>"P"</b>" the party, "<b>"O"</b>" sound and music, "<b>"M"</b>" music on or off, "<b>"Esc"</b>" options, or close a panel."</li>
                <li>"Follow the road. Each town past the first is walled, and its guardian waits on the road outside. Slay it to open the gate. Reaching a town saves your progress there, and its waystone takes you to any other town whose gate stands open, or lets you change class."</li>
                <li>"Where the road runs off a cliff over a valley, take a flying robe from the rack on the cliff top, if your backpack has room. Carried, it opens whenever you drop far and glides you down unhurt. A low robe flies straight on, steers not at all, and leaves no hand free to fight; a higher one steers and frees the hands, though never wholly. Fall short and the valley floor is yours to climb out of."</li>
                <li>"Fall and an ally can revive you within 20 s. Otherwise you wake in your last town, a little poorer."</li>
                <li>"Mechanics mine ore and chop wood, then forge at a town anvil: heat, hammer, quench. Time each strike. Rare ore makes railguns and rocket launchers, and the anvil enhances any weapon up to +10."</li>
            </ul>
        </Pane>
    }
}

/// One labelled on/off switch.
#[component]
fn Switch(label: &'static str, note: &'static str, testid: &'static str, on: Signal<bool>, set: impl Fn(bool) + 'static) -> impl IntoView {
    view! {
        <label class="switch" data-testid=testid>
            <span class="switch-text">
                <b>{label}</b>
                <span class="note">{note}</span>
            </span>
            <input type="checkbox" role="switch" prop:checked=move || on.get()
                on:change=move |e| set(event_target_checked(&e))/>
            <span class="track" aria-hidden="true"><span class="knob"></span></span>
        </label>
    }
}

#[component]
fn Options(sv: Sv, ui: Ui) -> impl IntoView {
    let doc = web_sys::window().and_then(|w| w.document());
    let can_fill = doc.as_ref().is_some_and(|d| d.fullscreen_enabled());
    let full_now = move || web_sys::window().and_then(|w| w.document()).is_some_and(|d| d.fullscreen_element().is_some());
    let full = RwSignal::new(full_now());
    let change = window_event_listener(ev::fullscreenchange, move |_| full.set(full_now()));
    on_cleanup(move || change.remove());
    let fill = move |on: bool| {
        let Some(d) = web_sys::window().and_then(|w| w.document()) else {
            return;
        };
        if on {
            if let Some(root) = d.document_element() {
                let _ = root.request_fullscreen();
            }
        } else {
            d.exit_fullscreen();
        }
    };
    view! {
        <Pane ui title="Options".into()>
            <div class="switches">
                {can_fill.then(|| view! {
                    <Switch label="Full screen" note="Fill the screen with the world. Esc leaves it."
                        testid="fullscreen-switch" on=full.into() set=fill/>
                })}
                <Switch label="Sound effects" note="Blows, spells, level-ups, and gates."
                    testid="sound-switch" on=ui.sound.into()
                    set=move |on| sv.with_value(|sh| sh.borrow_mut().set_sound(on))/>
                <Switch label="Music" note="Grows more intense as enemies close in. M toggles it."
                    testid="music-switch" on=ui.music.into()
                    set=move |on| sv.with_value(|sh| sh.borrow_mut().set_music(on))/>
            </div>
            <Invite/>
            <div class="row options-foot">
                <button class="yes" data-testid="resume" on:click=move |_| ui.panel.set(Panel::None)>"Back to the road"</button>
                <button data-testid="leave" title="Your hero keeps what it saved at its last town" on:click=move |_| sv.with_value(play::leave_room)>"Leave room"</button>
            </div>
        </Pane>
    }
}
