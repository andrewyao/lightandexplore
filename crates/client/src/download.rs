//! The figures and models, downloaded apart from the wasm so the first page
//! shows before they arrive. `start` as the page opens; `ready` before making a
//! `Gpu`; `progress` for the player who waits.

use std::cell::{Cell, RefCell};

use art::{BYTES, Files, URLS};
use client::loading::Loading;
use js_sys::{Array, Promise, Reflect, Uint8Array};
use lightrender::assets::Installed;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, future_to_promise};

#[derive(Clone)]
enum State {
    Idle,
    /// Settles once every file is here, or as soon as one fails.
    Fetching(Promise),
    Installed(Installed),
}

thread_local! {
    static STATE: RefCell<State> = const { RefCell::new(State::Idle) };
    static LOADED: Cell<usize> = const { Cell::new(0) };
}

/// Starts every download at once, unless they are under way or done.
pub fn start() {
    STATE.with_borrow_mut(|s| {
        if matches!(s, State::Idle) {
            LOADED.set(0);
            let files = [URLS.figures, URLS.beasts, URLS.props, URLS.weapons].map(|url| future_to_promise(fetch(url)));
            *s = State::Fetching(Promise::all(&Array::from_iter(files)));
        }
    });
}

/// How much has arrived.
pub fn progress() -> Loading {
    Loading::files(LOADED.get(), BYTES)
}

/// The downloads, installed. A failure forgets them, so the next call fetches
/// them again.
pub async fn ready() -> Result<Installed, String> {
    start();
    let pending = match STATE.with_borrow(Clone::clone) {
        State::Installed(done) => return Ok(done),
        State::Fetching(pending) => pending,
        State::Idle => unreachable!("`start` just ran"),
    };
    let result = finish(pending).await;
    STATE.set(result.as_ref().map_or(State::Idle, |&done| State::Installed(done)));
    result
}

async fn finish(pending: Promise) -> Result<Installed, String> {
    let files = Array::from(&JsFuture::from(pending).await.map_err(|e| describe(&e))?);
    let files: [Vec<u8>; 4] = std::array::from_fn(|i| Uint8Array::new(&files.get(i as u32)).to_vec());
    let [figures, beasts, props, weapons] = files.each_ref().map(Vec::as_slice);
    art::install(Files { figures, beasts, props, weapons }).map_err(|bad| format!("bad asset: {bad:?}"))
}

/// The file at `url`, counted into `LOADED` as it comes.
async fn fetch(url: &'static str) -> Result<JsValue, JsValue> {
    let window = web_sys::window().ok_or("no window")?;
    let resp: web_sys::Response = JsFuture::from(window.fetch_with_str(url)).await?.dyn_into()?;
    if !resp.ok() {
        return Err(format!("{url}: HTTP {}", resp.status()).into());
    }
    let reader: web_sys::ReadableStreamDefaultReader = resp.body().ok_or("no body")?.get_reader().dyn_into()?;
    let mut file = Vec::new();
    loop {
        let read = JsFuture::from(reader.read()).await?;
        if Reflect::get(&read, &"done".into())?.is_truthy() {
            return Ok(Uint8Array::from(&file[..]).into());
        }
        let part: Uint8Array = Reflect::get(&read, &"value".into())?.dyn_into()?;
        file.extend(part.to_vec());
        LOADED.set(LOADED.get() + part.length() as usize);
    }
}

fn describe(e: &JsValue) -> String {
    match e.dyn_ref::<js_sys::Error>() {
        Some(e) => e.message().into(),
        None => e.as_string().unwrap_or_else(|| format!("{e:?}")),
    }
}
