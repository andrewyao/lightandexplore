//! lightandexplore's art, which it installs into lightrender before it
//! draws: the people, the animals, and the models (the scenery and the
//! weapons). Native builds embed them. The web client fetches them apart
//! from the wasm, so its first page shows before they arrive, and
//! `install`s them before it makes a `Gpu`.
//!
//! `assets/props.bin` is baked by `examples/bake_props/`, its trees grown
//! there and the rest from Quaternius's Stylized Nature MegaKit, and
//! `assets/weapons.bin` by `examples/bake_weapons.rs` from CC0 weapon
//! models (see `assets/README.md`). Packs come and go at run time
//! (`Gpu::load_pack`).

use glam::Vec3;
use lightrender::assets::{self, Assets, Installed};
use lightrender::figure::BadAsset;
use lightrender::{ModelId, ModelInfo};

/// One of each asset.
#[derive(Clone, Copy, Debug)]
pub struct Files<T> {
    pub figures: T,
    pub beasts: T,
    pub props: T,
    pub weapons: T,
}

/// Where the web client fetches each asset, relative to the page.
pub const URLS: Files<&str> = Files {
    figures: env!("LIGHTSEEK_URL_FIGURES"),
    beasts: env!("LIGHTSEEK_URL_BEASTS"),
    props: env!("LIGHTSEEK_URL_PROPS"),
    weapons: env!("LIGHTSEEK_URL_WEAPONS"),
};

/// The web client's downloads, in `ready`'s order.
#[cfg(target_arch = "wasm32")]
const ORDER: [&str; 4] = [URLS.figures, URLS.beasts, URLS.props, URLS.weapons];

/// Starts the web client's downloads, as the page opens.
#[cfg(target_arch = "wasm32")]
pub fn fetch() {
    lightrender::web::start(&ORDER);
}

/// The fetched assets, installed: what a web `Gpu` waits on.
#[cfg(target_arch = "wasm32")]
pub async fn ready() -> Result<Installed, lightrender::web::LoadError> {
    lightrender::web::ready(ORDER, |[figures, beasts, props, weapons]| install(Files { figures, beasts, props, weapons })).await
}

/// Parses the assets into lightrender, once.
pub fn install(files: Files<&[u8]>) -> Result<Installed, BadAsset> {
    assets::install(Assets {
        figures: files.figures,
        beasts: files.beasts,
        models: &[files.props, files.weapons],
        info: &Model::ALL.map(Model::info),
        surfaces: None,
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub const EMBEDDED: Files<&[u8]> = Files {
    figures: include_bytes!(env!("LIGHTSEEK_FIGURES")),
    beasts: include_bytes!("../assets/beasts.bin"),
    props: include_bytes!("../assets/props.bin"),
    weapons: include_bytes!("../assets/weapons.bin"),
};

/// The embedded assets, installed on the first call. Native code calls
/// this before it draws or asks after a model or a figure.
#[cfg(not(target_arch = "wasm32"))]
pub fn installed() -> Installed {
    install(EMBEDDED).expect("the embedded assets parse: `the_embedded_models_parse` checks them")
}

/// A model, scenery or weapon, in `Model::ALL` order.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Model {
    /// A tree of `TreeKind`, variant 0 to `TreeKind::VARIANTS - 1` (see
    /// `Model::tree`), 9 to 12 m tall, its base at the origin. Its tint
    /// colours its leaves; its wood keeps its own.
    Tree(TreeKind, u8),
    /// The flowering bush without its flowers.
    Bush,
    FlowerBush,
    RockA,
    RockB,
    RockC,
    /// A clump of grass about half a metre tall, painted on crossed cards.
    /// Its tint is the colour of the land it grows from: the roots take it,
    /// lightening toward the tips.
    Grass,
    /// Ground cover a hand or two high.
    Mushroom,
    Fern,
    Clover,
    Plant,
    /// A tree's stump, half a metre tall.
    Stump,
    /// A fallen trunk 3 m long, lying along X, half sunk at its origin.
    Log,
    /// `Tree` with the same seed, grown for the distance and the wider
    /// shadow maps: its outline, in a fraction of the triangles.
    FarTree(TreeKind, u8),
    Weapon(Weapon),
}

/// A kind of tree the bake grows, each in `VARIANTS` variants.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TreeKind {
    /// White-barked and slender.
    Birch,
    /// A beech or a maple, round-crowned.
    Broadleaf,
    /// A spruce or a fir, its boughs in drooping tiers.
    Spruce,
}

impl TreeKind {
    pub const ALL: [TreeKind; 3] = [TreeKind::Birch, TreeKind::Broadleaf, TreeKind::Spruce];
    pub const VARIANTS: u8 = 3;
}

/// A weapon as a hand holds it: the grip at the origin, pointing along +X
/// (the blade, the barrel, the shield's face, the arrow's flight), its top
/// or flat along +Y, in real-world metres. A blade's edge and an axe's bit
/// face +Z.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Weapon {
    Sword,
    Axe,
    Katana,
    /// A heater shield, its face along +X and its point down.
    Shield,
    Staff,
    /// Limbs along Y, the string behind the grip.
    Bow,
    Pistol,
    AssaultRifle,
    Wrench,
    FlameThrower,
    LightningGun,
    Railgun,
    RocketLauncher,
}

impl Weapon {
    pub const ALL: [Weapon; 13] = [
        Weapon::Sword,
        Weapon::Axe,
        Weapon::Katana,
        Weapon::Shield,
        Weapon::Staff,
        Weapon::Bow,
        Weapon::Pistol,
        Weapon::AssaultRifle,
        Weapon::Wrench,
        Weapon::FlameThrower,
        Weapon::LightningGun,
        Weapon::Railgun,
        Weapon::RocketLauncher,
    ];
}

impl Model {
    /// The models `assets/props.bin` holds, in its order.
    pub const SCENERY: [Model; 30] = [
        Model::Tree(TreeKind::Birch, 0),
        Model::Tree(TreeKind::Birch, 1),
        Model::Tree(TreeKind::Birch, 2),
        Model::Tree(TreeKind::Broadleaf, 0),
        Model::Tree(TreeKind::Broadleaf, 1),
        Model::Tree(TreeKind::Broadleaf, 2),
        Model::Tree(TreeKind::Spruce, 0),
        Model::Tree(TreeKind::Spruce, 1),
        Model::Tree(TreeKind::Spruce, 2),
        Model::Bush,
        Model::FlowerBush,
        Model::RockA,
        Model::RockB,
        Model::RockC,
        Model::Grass,
        Model::Mushroom,
        Model::Fern,
        Model::Clover,
        Model::Plant,
        Model::Stump,
        Model::Log,
        Model::FarTree(TreeKind::Birch, 0),
        Model::FarTree(TreeKind::Birch, 1),
        Model::FarTree(TreeKind::Birch, 2),
        Model::FarTree(TreeKind::Broadleaf, 0),
        Model::FarTree(TreeKind::Broadleaf, 1),
        Model::FarTree(TreeKind::Broadleaf, 2),
        Model::FarTree(TreeKind::Spruce, 0),
        Model::FarTree(TreeKind::Spruce, 1),
        Model::FarTree(TreeKind::Spruce, 2),
    ];

    /// The scenery, then the weapons: the library's order.
    pub const ALL: [Model; Model::SCENERY.len() + Weapon::ALL.len()] = {
        let mut all = [Model::Bush; Model::SCENERY.len() + Weapon::ALL.len()];
        let mut i = 0;
        while i < all.len() {
            all[i] = if i < Model::SCENERY.len() {
                Model::SCENERY[i]
            } else {
                Model::Weapon(Weapon::ALL[i - Model::SCENERY.len()])
            };
            i += 1;
        }
        all
    };

    /// Variant `n` of `species`, any `n` standing for one of them.
    pub fn tree(species: TreeKind, n: u8) -> Model {
        Model::Tree(species, n % TreeKind::VARIANTS)
    }

    /// Where it stands in `Model::ALL`, the order the files hold.
    fn index(self) -> usize {
        Model::ALL.iter().position(|&m| m == self).expect("`Model::ALL` lists every model")
    }

    /// What draws in its place far off: a tree's far twin, or itself.
    pub fn far(self) -> Model {
        match self {
            Model::Tree(kind, n) => Model::FarTree(kind, n),
            m => m,
        }
    }

    /// Whether it is small ground cover, whose shadow is lost at a
    /// distance.
    pub fn underfoot(self) -> bool {
        matches!(self, Model::Grass | Model::Mushroom | Model::Fern | Model::Clover | Model::Plant)
    }

    /// Its name in the files.
    pub fn name(self) -> &'static str {
        NAMES[self.index()]
    }

    /// What lightrender must know of it.
    fn info(self) -> ModelInfo {
        ModelInfo {
            name: self.name(),
            far: (self.far() != self).then(|| self.far().into()),
            underfoot: self.underfoot(),
        }
    }

    /// How tall it stands, at scale 1, in metres.
    pub fn height(self) -> f32 {
        ModelId::from(self).height()
    }

    /// No point of it lies farther than this from its origin, at scale 1.
    pub fn reach(self) -> f32 {
        ModelId::from(self).reach()
    }

    /// The box its leaves fill, at scale 1, or the whole model's if it has
    /// none: least corner, then greatest.
    pub fn crown(self) -> (Vec3, Vec3) {
        ModelId::from(self).crown()
    }

    /// The box the whole model fills, at scale 1: least corner, then
    /// greatest.
    pub fn bounds(self) -> (Vec3, Vec3) {
        ModelId::from(self).bounds()
    }

    /// How many triangles it draws.
    pub fn triangles(self) -> u32 {
        ModelId::from(self).triangles()
    }

    /// The model `id` names, if it is one of these.
    pub fn of(id: ModelId) -> Option<Model> {
        Model::ALL.get(usize::from(id.0)).copied()
    }
}

/// Each model's name in `props.bin` and `weapons.bin`, in `Model::ALL` order.
const NAMES: [&str; Model::ALL.len()] = [
    "birch-0", "birch-1", "birch-2", "broadleaf-0", "broadleaf-1", "broadleaf-2", "spruce-0", "spruce-1", "spruce-2",
    "bush", "flowerbush", "rock1", "rock2", "rock3", "grass", "mushroom", "fern", "clover", "plant", "stump", "log",
    "birch-0-far", "birch-1-far", "birch-2-far", "broadleaf-0-far", "broadleaf-1-far", "broadleaf-2-far", "spruce-0-far",
    "spruce-1-far", "spruce-2-far", "sword", "axe", "katana", "shield", "staff", "bow", "pistol", "rifle", "wrench",
    "flamethrower", "lightning", "railgun", "rocket",
];

impl From<Model> for ModelId {
    fn from(m: Model) -> ModelId {
        ModelId(u16::try_from(m.index()).expect("fewer than 65536 models"))
    }
}

impl From<Weapon> for ModelId {
    fn from(w: Weapon) -> ModelId {
        Model::Weapon(w).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_model_maps_to_its_place_and_back() {
        for (n, m) in Model::ALL.into_iter().enumerate() {
            assert_eq!(ModelId::from(m), ModelId(n as u16));
            assert_eq!(Model::of(m.into()), Some(m));
        }
        assert_eq!(Model::of(ModelId(Model::ALL.len() as u16)), None);
    }

    #[test]
    fn the_embedded_models_parse() {
        installed();
        for m in Model::SCENERY {
            assert!(m.height() > 0.2, "{m:?} stands {}", m.height());
            assert!(m.reach() >= m.height());
        }
        for s in TreeKind::ALL {
            for n in 0..TreeKind::VARIANTS {
                let tree = Model::tree(s, n);
                assert!(tree.height() > 7.0, "{tree:?} stands {}", tree.height());
                // Its leaves stay off the ground: a broadleaf's well above
                // it, a spruce's boughs sweeping down nearly to it.
                let lowest = if s == TreeKind::Spruce { 0.0 } else { 1.5 };
                assert!(tree.crown().0.y > lowest, "{tree:?}'s leaves reach {}", tree.crown().0.y);
            }
        }
        assert_eq!(Model::tree(TreeKind::Birch, TreeKind::VARIANTS), Model::Tree(TreeKind::Birch, 0));
        // A rock is all crown.
        assert!(Model::RockA.height() < 3.0);
        assert!(Model::RockA.crown().0.y < 0.0);
    }

    #[test]
    fn a_far_tree_stands_as_its_tree_does_in_a_fraction_of_the_triangles() {
        installed();
        for s in TreeKind::ALL {
            for n in 0..TreeKind::VARIANTS {
                let (near, far) = (Model::tree(s, n), Model::tree(s, n).far());
                assert_eq!(far, Model::FarTree(s, n));
                assert!(
                    (far.height() - near.height()).abs() < 1.0,
                    "{far:?} stands {} to {}",
                    far.height(),
                    near.height()
                );
                let (a, b) = (near.bounds(), far.bounds());
                assert!(a.0.distance(b.0) < 1.5 && a.1.distance(b.1) < 1.5, "{far:?} fills {b:?}, {near:?} {a:?}");
                assert!(
                    far.triangles() * 3 < near.triangles(),
                    "{far:?}: {} of {}",
                    far.triangles(),
                    near.triangles()
                );
            }
        }
    }

    #[test]
    fn every_weapon_is_held_at_its_grip_and_sized_for_a_hand() {
        installed();
        for w in Weapon::ALL {
            let (lo, hi) = Model::Weapon(w).bounds();
            let long = (hi - lo).max_element();
            assert!((0.2..1.8).contains(&long), "{w:?} is {long} m long");
            // The hand closes on the origin, inside the weapon's box.
            assert!(
                lo.cmple(Vec3::splat(0.02)).all() && hi.cmpge(Vec3::splat(-0.02)).all(),
                "{w:?} spans {lo} to {hi}"
            );
        }
        // What cuts or fires reaches well ahead of the hand.
        for w in [Weapon::Sword, Weapon::Katana, Weapon::Pistol, Weapon::Railgun] {
            let (lo, hi) = Model::Weapon(w).bounds();
            assert!(hi.x > -lo.x * 2.0, "{w:?} reaches {} ahead, {} behind", hi.x, -lo.x);
        }
    }
}
