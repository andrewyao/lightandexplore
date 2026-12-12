//! The engine's people, animals, and models, fetched apart from the wasm.
//! `start` runs as the page opens, so they come down while you pick a hero;
//! a room awaits `ready` before it makes its `Gpu`.

use std::cell::RefCell;

use art::{Files, URLS};
use lightrender::assets::Installed;
use js_sys::{ArrayBuffer, Promise, Uint8Array};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, future_to_promise};

#[derive(Clone)]
enum State {
    Idle,
    Fetching(Files<Promise>),
    Installed(Installed),
}

thread_local! {
    static STATE: RefCell<State> = const { RefCell::new(State::Idle) };
}

/// Starts all four downloads at once, unless they are under way or done.
pub fn start() {
    STATE.with_borrow_mut(|s| {
        if matches!(s, State::Idle) {
            *s = State::Fetching(URLS.map(|url| future_to_promise(fetch(url))));
        }
    });
}

/// The assets, installed into the engine. A failure forgets the downloads,
/// so the next call fetches them again.
pub async fn ready() -> Result<Installed, String> {
    start();
    let pending = match STATE.with_borrow(Clone::clone) {
        State::Installed(done) => return Ok(done),
        State::Fetching(pending) => pending,
        State::Idle => unreachable!("`start` just ran"),
    };
    let result = install(pending).await;
    STATE.set(match result {
        Ok(done) => State::Installed(done),
        Err(_) => State::Idle,
    });
    result
}

async fn install(pending: Files<Promise>) -> Result<Installed, String> {
    let figures = bytes(&pending.figures).await?;
    let beasts = bytes(&pending.beasts).await?;
    let props = bytes(&pending.props).await?;
    let weapons = bytes(&pending.weapons).await?;
    art::install(Files {
        figures: &figures[..],
        beasts: &beasts[..],
        props: &props[..],
        weapons: &weapons[..],
    })
    .map_err(|e| format!("bad asset: {e:?}"))
}

async fn bytes(pending: &Promise) -> Result<Vec<u8>, String> {
    let buf = JsFuture::from(pending.clone()).await.map_err(|e| describe(&e))?;
    Ok(Uint8Array::new(&buf).to_vec())
}

async fn fetch(url: &'static str) -> Result<JsValue, JsValue> {
    let window = web_sys::window().ok_or("no window")?;
    let resp: web_sys::Response = JsFuture::from(window.fetch_with_str(url)).await?.dyn_into()?;
    if !resp.ok() {
        return Err(format!("{url}: HTTP {}", resp.status()).into());
    }
    let buf: ArrayBuffer = JsFuture::from(resp.array_buffer()?).await?.dyn_into()?;
    Ok(buf.into())
}

fn describe(e: &JsValue) -> String {
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}
