//! The people, animals, and models every scene draws. Native builds embed
//! them. The web client fetches them apart from the wasm, so its first page
//! shows before they arrive, and `install`s them before it makes a `Gpu`.

use std::sync::{Arc, OnceLock};

use crate::figure::{BadAsset, Figures};
use crate::model::Library;

/// One of each asset.
#[derive(Clone, Copy, Debug)]
pub struct Files<T> {
    pub figures: T,
    pub beasts: T,
    pub props: T,
    pub weapons: T,
}

impl<T> Files<T> {
    pub fn map<U>(self, mut f: impl FnMut(T) -> U) -> Files<U> {
        Files {
            figures: f(self.figures),
            beasts: f(self.beasts),
            props: f(self.props),
            weapons: f(self.weapons),
        }
    }
}

/// Where the web client fetches each asset, relative to the page.
pub const URLS: Files<&str> = Files {
    figures: env!("LIGHTSEEK_URL_FIGURES"),
    beasts: env!("LIGHTSEEK_URL_BEASTS"),
    props: env!("LIGHTSEEK_URL_PROPS"),
    weapons: env!("LIGHTSEEK_URL_WEAPONS"),
};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) const EMBEDDED: Files<&[u8]> = Files {
    figures: include_bytes!(env!("LIGHTSEEK_FIGURES")),
    beasts: include_bytes!("../assets/beasts.bin"),
    props: include_bytes!("../assets/props.bin"),
    weapons: include_bytes!("../assets/weapons.bin"),
};

pub(crate) struct Loaded {
    pub figures: Arc<Figures>,
    pub beasts: Vec<Arc<Figures>>,
    pub library: Library,
}

static LOADED: OnceLock<Loaded> = OnceLock::new();

/// Proof the assets are installed, which a `Gpu` needs.
#[derive(Clone, Copy, Debug)]
pub struct Installed(());

/// Parses the assets and keeps them for every scene. Once they are in,
/// installing again changes nothing.
pub fn install(files: Files<&[u8]>) -> Result<Installed, BadAsset> {
    if LOADED.get().is_none() {
        let _ = LOADED.set(parse(files)?);
    }
    Ok(Installed(()))
}

fn parse(files: Files<&[u8]>) -> Result<Loaded, BadAsset> {
    Ok(Loaded {
        figures: Arc::new(Figures::parse(files.figures)?),
        beasts: Figures::parse_beasts(files.beasts)?.into_iter().map(Arc::new).collect(),
        library: Library::load(files.props, files.weapons)?,
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn loaded() -> &'static Loaded {
    LOADED.get_or_init(|| parse(EMBEDDED).expect("the embedded assets parse: the figure and model tests check them"))
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn loaded() -> &'static Loaded {
    LOADED.get().expect("`Gpu::from_canvas` takes `Installed`, so nothing draws before `install`")
}
