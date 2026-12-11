//! Static textured models: the scenery (trees, pines, bushes, rocks, and
//! what grows and lies on the forest floor) and the weapons heroes hold, each a mesh over a layer of one shared
//! texture array, leaves cut out of their texture's alpha.
//!
//! The assets are the committed `assets/props.bin`, baked by
//! `examples/bake_props/`, its trees grown there and the rest from
//! Quaternius's Stylized Nature MegaKit, and
//! `assets/weapons.bin`, baked by `examples/bake_weapons.rs` from CC0
//! weapon models (see `assets/README.md`). Both share one layout, every
//! number little-endian:
//!
//! ```text
//! "LSPR" u32 version (1)
//! u16 layer side, u8 layers, each: u32 length and a PNG of that side,
//!     square, its alpha the cutout
//! u8 models, in `Model::SCENERY` or `Weapon::ALL` order, each: u8 name
//!     length, name;
//!     u32 vertices, each: f32 x 3 position in metres from the model's
//!     origin, i8 x 4 normal (w unused), f32 x 2 texture coordinate (it
//!     may repeat), u8 layer, u8 shade (255: unshaded), u8 `Material` id
//!     (0: plain), u8 1 on an edge (metal a forged weapon draws as
//!     embers) else 0;
//!     u32 indices, each u16, three per triangle
//! ```

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3};

use crate::draw::{FogCut, Material};
use crate::figure::{BadAsset, Image, Reader, decode};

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

    /// Where it stands in `Model::ALL`.
    pub(crate) fn index(self) -> usize {
        Model::ALL
            .iter()
            .position(|&m| m == self)
            .expect("`Model::ALL` lists every model")
    }

    fn mesh(self) -> &'static Mesh {
        &library().models[self.index()]
    }

    /// What draws in its place far off: a tree's far twin, or itself.
    pub(crate) fn far(self) -> Model {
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

    /// How tall it stands, at scale 1, in metres.
    pub fn height(self) -> f32 {
        self.mesh().height
    }

    /// No point of it lies farther than this from its origin, at scale 1.
    pub fn reach(self) -> f32 {
        self.mesh().reach
    }

    /// The box its leaves fill, at scale 1, or the whole model's if it has
    /// none: least corner, then greatest.
    pub fn crown(self) -> (Vec3, Vec3) {
        self.mesh().crown
    }

    /// The box the whole model fills, at scale 1: least corner, then
    /// greatest.
    pub fn bounds(self) -> (Vec3, Vec3) {
        self.mesh().bounds
    }
}

/// The farthest the shader's wind moves a leaf: its reach, 0.35 m, at
/// 1.3 times a tree's height squared, plus flutter.
const WIND_REACH: f32 = 0.7;

/// One model placed in the world.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Placed {
    pub model: Model,
    /// Where its origin goes: a tree's base, a weapon's grip.
    pub at: Vec3,
    pub turn: Quat,
    /// Along its own axes, before `turn`: 1 is the size it was modelled at.
    pub scale: Vec3,
    /// Multiplies its leaves' and grass's texture, the rest keeping its
    /// own colours: 1 keeps the model's own.
    pub tint: [f32; 3],
    /// Its edges forged dark and split by glowing cracks, as
    /// `Material::Ember` draws.
    pub forged: bool,
}

impl Placed {
    /// Standing at `at`, turned `yaw` about the vertical.
    pub fn new(model: Model, at: Vec3, yaw: f32, scale: Vec3) -> Placed {
        Placed {
            model,
            at,
            turn: Quat::from_rotation_y(yaw),
            scale,
            tint: [1.0; 3],
            forged: false,
        }
    }

    /// `weapon` gripped at `at`, turned `turn` from its own frame.
    pub fn held(weapon: Weapon, at: Vec3, turn: Quat) -> Placed {
        Placed {
            model: Model::Weapon(weapon),
            at,
            turn,
            scale: Vec3::ONE,
            tint: [1.0; 3],
            forged: false,
        }
    }

    pub(crate) fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.turn, self.at)
    }

    /// Whether fog hides it and its shadow.
    pub fn hidden_by_fog(&self, cut: &FogCut) -> bool {
        let (centre, reach) = self.bound();
        cut.hides(centre, reach)
    }

    /// A sphere that holds it, however far the wind leans its leaves.
    pub(crate) fn bound(&self) -> (Vec3, f32) {
        let (lo, hi) = self.model.bounds();
        let centre = self.matrix().transform_point3((lo + hi) / 2.0);
        (centre, (hi - lo).length() / 2.0 * self.scale.abs().max_element() + WIND_REACH)
    }
}

/// One vertex as the GPU reads it.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub(crate) struct ModelVertex {
    pub position: [f32; 3],
    pub normal: [i8; 4],
    pub uv: [f32; 2],
    /// Texture layer, shade, `Material` id, 1 on an edge a forged weapon
    /// draws as embers.
    pub extra: [u8; 4],
}

#[derive(Debug)]
pub(crate) struct Mesh {
    /// Its run of `Library::indices`.
    pub first: u32,
    pub count: u32,
    height: f32,
    reach: f32,
    crown: (Vec3, Vec3),
    bounds: (Vec3, Vec3),
}

/// Every model in one vertex and index buffer, over one texture array.
#[derive(Debug)]
pub(crate) struct Library {
    pub vertices: Vec<ModelVertex>,
    /// Into `vertices` as a whole: WebGL2 has no base vertex.
    pub indices: Vec<u32>,
    pub models: Vec<Mesh>,
    pub layers: Vec<Image>,
}

#[cfg(test)]
const PROPS: &[u8] = crate::assets::EMBEDDED.props;
#[cfg(test)]
const WEAPONS: &[u8] = crate::assets::EMBEDDED.weapons;

pub(crate) fn library() -> &'static Library {
    &crate::assets::loaded().library
}

/// Most layers and vertices any props file may hold, so a bad length can't
/// ask for unbounded memory.
const MAX_LAYERS: usize = 32;
const MAX_LAYER_SIDE: usize = 2048;

impl Library {
    /// The scenery, then the weapons, as `Model::ALL` lists them.
    pub(crate) fn load(props: &[u8], weapons: &[u8]) -> Result<Library, BadAsset> {
        let mut lib = Library::parse(props, Model::SCENERY.len())?;
        lib.append(Library::parse(weapons, Weapon::ALL.len())?)?;
        Ok(lib)
    }

    /// `more`'s models after these, over the same texture array.
    fn append(&mut self, more: Library) -> Result<(), BadAsset> {
        let side = self.layers.first().map(|l| l.size);
        if more.layers.iter().any(|l| Some(l.size) != side)
            || self.layers.len() + more.layers.len() > MAX_LAYERS
        {
            return Err(BadAsset::Texture);
        }
        let layers = u8::try_from(self.layers.len()).map_err(|_| BadAsset::Texture)?;
        let vertices = u32::try_from(self.vertices.len()).map_err(|_| BadAsset::Truncated)?;
        let indices = u32::try_from(self.indices.len()).map_err(|_| BadAsset::Truncated)?;
        self.vertices.extend(more.vertices.into_iter().map(|mut v| {
            v.extra[0] += layers;
            v
        }));
        self.indices.extend(more.indices.into_iter().map(|i| i + vertices));
        self.models.extend(more.models.into_iter().map(|m| Mesh {
            first: m.first + indices,
            ..m
        }));
        self.layers.extend(more.layers);
        Ok(())
    }

    /// A library of `models` models.
    fn parse(bytes: &[u8], models: usize) -> Result<Library, BadAsset> {
        let mut r = Reader::new(bytes);
        if r.take(4)? != b"LSPR" || r.u32()? != 1 {
            return Err(BadAsset::Magic);
        }
        let side = r.u16()?;
        if side == 0 || side > MAX_LAYER_SIDE {
            return Err(BadAsset::Texture);
        }
        let count = usize::from(r.u8()?);
        if count == 0 || count > MAX_LAYERS {
            return Err(BadAsset::Texture);
        }
        let mut layers = Vec::with_capacity(count);
        for _ in 0..count {
            let len = r.u32()?;
            let image = decode(r.take(len)?).ok_or(BadAsset::Texture)?;
            if image.size as usize != side {
                return Err(BadAsset::Texture);
            }
            layers.push(image);
        }
        // A layer is a cutout if any of it is clear.
        let cutouts: Vec<bool> = layers
            .iter()
            .map(|l| l.pixels.chunks_exact(4).any(|t| t[3] < 128))
            .collect();
        let found = usize::from(r.u8()?);
        if found != models {
            return Err(BadAsset::Characters(found));
        }
        let mut out = Library {
            vertices: Vec::new(),
            indices: Vec::new(),
            models: Vec::with_capacity(models),
            layers,
        };
        for _ in 0..models {
            let name = usize::from(r.u8()?);
            r.take(name)?;
            let base = out.vertices.len();
            let n = r.u32()?;
            // 28 bytes each: the rest of the file must hold them.
            if n > r.left() / 28 {
                return Err(BadAsset::Truncated);
            }
            let (mut height, mut reach) = (0.0f32, 0.0f32);
            let mut whole = (Vec3::INFINITY, Vec3::NEG_INFINITY);
            let mut leaves = whole;
            for v in 0..n {
                let p = r.vec3()?;
                let normal = r.array::<4>()?.map(|b| b as i8);
                let uv = [r.f32()?, r.f32()?];
                let extra = r.array::<4>()?;
                if usize::from(extra[0]) >= count
                    || extra[2] > Material::Stone as u8
                    || !p.is_finite()
                    || !uv.iter().all(|c| c.is_finite())
                {
                    return Err(BadAsset::Vertex(base + v));
                }
                height = height.max(p.y);
                reach = reach.max(p.length());
                whole = (whole.0.min(p), whole.1.max(p));
                if cutouts[usize::from(extra[0])] {
                    leaves = (leaves.0.min(p), leaves.1.max(p));
                }
                out.vertices.push(ModelVertex {
                    position: p.to_array(),
                    normal,
                    uv,
                    extra,
                });
            }
            let first = out.indices.len();
            let k = r.u32()?;
            if k % 3 != 0 || k > r.left() / 2 {
                return Err(BadAsset::Index(first));
            }
            for i in 0..k {
                let at = r.u16()?;
                if at >= n {
                    return Err(BadAsset::Index(first + i));
                }
                let whole = u32::try_from(base + at).map_err(|_| BadAsset::Index(first + i))?;
                out.indices.push(whole);
            }
            out.models.push(Mesh {
                first: u32::try_from(first).map_err(|_| BadAsset::Index(first))?,
                count: u32::try_from(k).map_err(|_| BadAsset::Index(first))?,
                height,
                reach,
                crown: if leaves.0.x <= leaves.1.x {
                    leaves
                } else {
                    whole
                },
                bounds: whole,
            });
        }
        Ok(out)
    }

    /// The layers, each with its mips. Plain averaging keeps as much of a
    /// leaf as the full layer down to 16 texels a side, past where a leaf
    /// card covers a pixel.
    pub(crate) fn mips(&self) -> Vec<Vec<Image>> {
        self.layers.iter().map(Image::mips).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_models_parse() {
        let lib = Library::load(PROPS, WEAPONS).unwrap();
        assert_eq!(lib.models.len(), Model::ALL.len());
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
        for s in TreeKind::ALL {
            for n in 0..TreeKind::VARIANTS {
                let (near, far) = (Model::tree(s, n), Model::tree(s, n).far());
                assert_eq!(far, Model::FarTree(s, n));
                assert!((far.height() - near.height()).abs() < 1.0, "{far:?} stands {} to {}", far.height(), near.height());
                let (a, b) = (near.bounds(), far.bounds());
                assert!(a.0.distance(b.0) < 1.5 && a.1.distance(b.1) < 1.5, "{far:?} fills {b:?}, {near:?} {a:?}");
                assert!(far.mesh().count * 3 < near.mesh().count, "{far:?}: {} of {}", far.mesh().count, near.mesh().count);
            }
        }
    }

    #[test]
    fn every_weapon_is_held_at_its_grip_and_sized_for_a_hand() {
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

    #[test]
    fn a_truncated_or_corrupt_asset_is_an_error_not_a_panic() {
        for (asset, models) in [(PROPS, Model::SCENERY.len()), (WEAPONS, Weapon::ALL.len())] {
            for cut in [0, 3, 8, 11, 100, asset.len() / 2, asset.len() - 1] {
                assert!(Library::parse(&asset[..cut], models).is_err(), "cut at {cut}");
            }
            let mut bad = asset.to_vec();
            bad[0] = b'X';
            assert_eq!(Library::parse(&bad, models).unwrap_err(), BadAsset::Magic);
        }
    }
}
