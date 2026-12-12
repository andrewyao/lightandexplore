//! Bakes the weapons heroes hold into the compact `assets/weapons.bin` that
//! `engine::model` reads, in the same layout as `assets/props.bin`.
//!
//! cargo run --release -p engine --example bake_weapons -- \
//!     'Sword.glb=sword;fwd=+z;up=+x;grip=0.12,0.5;long=1.0;metal=Steel' ... \
//!     @flamethrower crates/engine/assets/weapons.bin
//!
//! Give them in `Weapon::ALL`'s order, `@flamethrower` included: the engine
//! finds a weapon's model by its place in that list.
//!
//! Each GLB becomes one model, in the order given: every primitive of every
//! mesh node in the default scene, moved by its node's transform, then set
//! in the frame a hand holds it by. After the name, `;` options say how:
//!
//! - `fwd` and `up`: the file's axes, signed, that become +X (along the
//!   blade or barrel) and +Y (the gun's top, the blade's flat); the third
//!   is their cross product.
//! - `grip=F,U`: the hand's place, as fractions of the turned box along X
//!   and Y, centred across Z. It becomes the origin.
//! - `long=M`: the box's longest side, in metres.
//! - `metal=A,B` and `glow=A`: the materials drawn as metal or as lit from
//!   within. The rest are plain.
//! - `edge=A,B`: metal that a forged weapon draws as glowing embers: its
//!   blade or head, not its fittings.
//!
//! `@flamethrower` builds a flamethrower, since no public-domain model fits:
//! a fuel tank, a finned barrel, a flared nozzle, and a pilot light.
//!
//! The models are flat colours: each material's base colour becomes one
//! cell of a palette, the library's one texture layer. See `model.rs` for
//! the byte layout.

use std::error::Error;
use std::f32::consts::{PI, TAU};
use std::path::PathBuf;

use glam::{Mat3, Mat4, Vec2, Vec3};
use gltf::Gltf;

/// The palette's side: the props' layer side, since both share one array.
const LAYER: u32 = 512;
/// Cells along each side of the palette.
const CELLS: u32 = 16;

const PLAIN: u8 = 0;
const METAL: u8 = 10;
const GLOW: u8 = 12;
/// Marks an edge's material, in the bake only: written out as metal with
/// the vertex's last byte set.
const EDGE: u8 = 0x80;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [inputs @ .., out] = args.as_slice() else {
        return Err("usage: bake_weapons SPEC... OUT.bin".into());
    };
    if inputs.is_empty() || inputs.len() > 255 {
        return Err("give between 1 and 255 models".into());
    }
    let mut palette = Palette::default();
    let mut models = Vec::new();
    for spec in inputs {
        let (name, model) = if spec == "@flamethrower" {
            ("flamethrower".to_owned(), flamethrower(&mut palette)?)
        } else {
            let spec = Spec::parse(spec)?;
            let doc = Gltf::open(&spec.path).map_err(|e| format!("{}: {e}", spec.path.display()))?;
            let model = read_model(&doc, &spec, &mut palette).map_err(|e| format!("{}: {e}", spec.name))?;
            (spec.name.clone(), spec.hold(model))
        };
        let (lo, hi) = model.bounds();
        println!(
            "{name}: {} vertices, {} triangles, from {lo:.3} to {hi:.3}",
            model.vertices.len(),
            model.indices.len() / 3
        );
        models.push((name, model));
    }

    let mut bytes = Vec::new();
    bytes.extend(b"LSPR");
    bytes.extend(1u32.to_le_bytes());
    bytes.extend(u16::try_from(LAYER)?.to_le_bytes());
    bytes.push(1);
    let png = palette.png()?;
    bytes.extend(u32::try_from(png.len())?.to_le_bytes());
    bytes.extend(png);
    bytes.push(u8::try_from(models.len())?);
    for (name, model) in &models {
        bytes.push(u8::try_from(name.len())?);
        bytes.extend(name.as_bytes());
        bytes.extend(u32::try_from(model.vertices.len())?.to_le_bytes());
        for v in &model.vertices {
            for c in v.position.to_array() {
                bytes.extend(c.to_le_bytes());
            }
            let n = v.normal.normalize_or(Vec3::Y);
            let snorm = |c: f32| (c * 127.0).round().clamp(-127.0, 127.0) as i8 as u8;
            bytes.extend([snorm(n.x), snorm(n.y), snorm(n.z), 0]);
            for c in palette.uv(v.cell) {
                bytes.extend(c.to_le_bytes());
            }
            // Layer 0, the palette; full shade; the material; whether it is
            // an edge.
            bytes.extend([0, 255, v.material & !EDGE, u8::from(v.material & EDGE != 0)]);
        }
        bytes.extend(u32::try_from(model.indices.len())?.to_le_bytes());
        for i in &model.indices {
            bytes.extend(i.to_le_bytes());
        }
    }
    std::fs::write(out, &bytes)?;
    println!("{out}: {} colours, {} models, {} KiB", palette.colours.len(), models.len(), bytes.len() / 1024);
    Ok(())
}

/// How one GLB becomes a held model.
struct Spec {
    path: PathBuf,
    name: String,
    /// The file's axes that become +X and +Y.
    fwd: Vec3,
    up: Vec3,
    grip: Option<[f32; 2]>,
    long: Option<f32>,
    metal: Vec<String>,
    edge: Vec<String>,
    glow: Vec<String>,
}

impl Spec {
    fn parse(spec: &str) -> Result<Spec> {
        let mut parts = spec.split(';');
        let head = parts.next().unwrap_or_default();
        let (path, name) = head.split_once('=').ok_or("give each model a name: PATH=NAME")?;
        let mut out = Spec {
            path: PathBuf::from(path),
            name: name.to_owned(),
            fwd: Vec3::X,
            up: Vec3::Y,
            grip: None,
            long: None,
            metal: Vec::new(),
            edge: Vec::new(),
            glow: Vec::new(),
        };
        for option in parts {
            let (key, value) = option.split_once('=').ok_or_else(|| format!("{option}: not key=value"))?;
            let list = || value.split(',').map(str::to_owned).collect::<Vec<_>>();
            match key {
                "fwd" => out.fwd = axis(value)?,
                "up" => out.up = axis(value)?,
                "grip" => {
                    let (f, u) = value.split_once(',').ok_or("grip=F,U")?;
                    out.grip = Some([f.parse()?, u.parse()?]);
                }
                "long" => out.long = Some(value.parse()?),
                "metal" => out.metal = list(),
                "edge" => out.edge = list(),
                "glow" => out.glow = list(),
                _ => return Err(format!("{key}: no such option").into()),
            }
        }
        if out.fwd.dot(out.up) != 0.0 {
            return Err(format!("{}: fwd and up must differ in axis", out.name).into());
        }
        Ok(out)
    }

    /// What a vertex of `material` is drawn as.
    fn material(&self, material: &str) -> u8 {
        if self.edge.iter().any(|m| m == material) {
            METAL | EDGE
        } else if self.metal.iter().any(|m| m == material) {
            METAL
        } else if self.glow.iter().any(|m| m == material) {
            GLOW
        } else {
            PLAIN
        }
    }

    /// `model` turned, moved, and scaled into the frame its grip defines.
    fn hold(&self, mut model: Model) -> Model {
        let side = self.fwd.cross(self.up);
        let turn = Mat3::from_cols(self.fwd, self.up, side).transpose();
        for v in &mut model.vertices {
            v.position = turn * v.position;
            v.normal = turn * v.normal;
        }
        let (lo, hi) = model.bounds();
        let grip = match self.grip {
            Some([f, u]) => Vec3::new(lo.x + (hi.x - lo.x) * f, lo.y + (hi.y - lo.y) * u, (lo.z + hi.z) / 2.0),
            None => Vec3::ZERO,
        };
        let scale = self.long.map_or(1.0, |m| m / (hi - lo).max_element());
        for v in &mut model.vertices {
            v.position = (v.position - grip) * scale;
        }
        model
    }
}

fn axis(s: &str) -> Result<Vec3> {
    let (sign, rest) = match s.split_at_checked(1) {
        Some(("-", rest)) => (-1.0, rest),
        Some(("+", rest)) => (1.0, rest),
        _ => (1.0, s),
    };
    let a = match rest {
        "x" => Vec3::X,
        "y" => Vec3::Y,
        "z" => Vec3::Z,
        _ => return Err(format!("{s}: not an axis such as +x or -z").into()),
    };
    Ok(a * sign)
}

struct Vertex {
    position: Vec3,
    normal: Vec3,
    /// Its colour's cell in the palette.
    cell: u8,
    material: u8,
}

#[derive(Default)]
struct Model {
    vertices: Vec<Vertex>,
    indices: Vec<u16>,
}

impl Model {
    fn bounds(&self) -> (Vec3, Vec3) {
        self.vertices
            .iter()
            .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), v| (lo.min(v.position), hi.max(v.position)))
    }

    fn push(&mut self, position: Vec3, normal: Vec3, cell: u8, material: u8) -> Result<u16> {
        let i = u16::try_from(self.vertices.len()).map_err(|_| "over 65535 vertices")?;
        self.vertices.push(Vertex {
            position,
            normal,
            cell,
            material,
        });
        Ok(i)
    }
}

/// The flat colours, sRGB, each a cell of one layer.
#[derive(Default)]
struct Palette {
    colours: Vec<[u8; 3]>,
}

impl Palette {
    fn cell(&mut self, rgb: [u8; 3]) -> Result<u8> {
        if let Some(i) = self.colours.iter().position(|&c| c == rgb) {
            return Ok(u8::try_from(i)?);
        }
        if self.colours.len() >= (CELLS * CELLS) as usize {
            return Err("over 256 colours".into());
        }
        self.colours.push(rgb);
        Ok(u8::try_from(self.colours.len() - 1)?)
    }

    /// A linear base colour's cell.
    fn linear(&mut self, rgb: [f32; 3]) -> Result<u8> {
        self.cell(rgb.map(to_srgb))
    }

    /// The middle of `cell`: flat triangles sample it alone, at any mip
    /// their zero derivatives pick.
    fn uv(&self, cell: u8) -> [f32; 2] {
        let (x, y) = (u32::from(cell) % CELLS, u32::from(cell) / CELLS);
        [(x as f32 + 0.5) / CELLS as f32, (y as f32 + 0.5) / CELLS as f32]
    }

    fn png(&self) -> Result<Vec<u8>> {
        let side = LAYER / CELLS;
        let mut pixels = Vec::with_capacity((LAYER * LAYER * 4) as usize);
        for y in 0..LAYER {
            for x in 0..LAYER {
                let cell = (y / side * CELLS + x / side) as usize;
                let [r, g, b] = self.colours.get(cell).copied().unwrap_or([255, 0, 255]);
                pixels.extend([r, g, b, 255]);
            }
        }
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, LAYER, LAYER);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::High);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&pixels)?;
        writer.finish()?;
        Ok(out)
    }
}

fn to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round() as u8
}

/// Every primitive in `doc`, in the file's frame, each its material's flat
/// colour.
fn read_model(doc: &Gltf, spec: &Spec, palette: &mut Palette) -> Result<Model> {
    let bin = doc.blob.as_deref().ok_or("no binary chunk")?;
    let scene = doc.default_scene().or_else(|| doc.scenes().next()).ok_or("no scene")?;
    for name in spec.metal.iter().chain(&spec.glow) {
        if !doc.materials().any(|m| m.name() == Some(name)) {
            return Err(format!("no material {name}").into());
        }
    }
    let mut out = Model::default();
    let mut stack: Vec<(gltf::Node<'_>, Mat4)> = scene.nodes().map(|n| (n, Mat4::IDENTITY)).collect();
    while let Some((node, parent)) = stack.pop() {
        let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        stack.extend(node.children().map(|c| (c, world)));
        let Some(mesh) = node.mesh() else { continue };
        let turn = world.inverse().transpose();
        for prim in mesh.primitives() {
            let material = prim.material();
            if material.pbr_metallic_roughness().base_color_texture().is_some() {
                return Err("a textured material: only flat colours bake".into());
            }
            let [r, g, b, _] = material.pbr_metallic_roughness().base_color_factor();
            let cell = palette.linear([r, g, b])?;
            let kind = spec.material(material.name().unwrap_or_default());
            let reader = prim.reader(|b| (b.index() == 0).then_some(bin));
            let positions: Vec<[f32; 3]> = reader.read_positions().ok_or("no positions")?.collect();
            let normals: Vec<[f32; 3]> = reader.read_normals().ok_or("no normals")?.collect();
            if normals.len() != positions.len() {
                return Err("short normals".into());
            }
            let base = u16::try_from(out.vertices.len())?;
            for (p, n) in positions.iter().zip(&normals) {
                out.push(
                    world.transform_point3(Vec3::from(*p)),
                    turn.transform_vector3(Vec3::from(*n)).normalize_or(Vec3::Y),
                    cell,
                    kind,
                )?;
            }
            let indices: Vec<u32> = match reader.read_indices() {
                Some(i) => i.into_u32().collect(),
                None => (0..positions.len() as u32).collect(),
            };
            for i in indices {
                out.indices.push(base + u16::try_from(i)?);
            }
        }
    }
    if out.indices.is_empty() {
        return Err("no triangles".into());
    }
    Ok(out)
}

/// Builds solids into a model, each one colour and material.
struct Kit<'a> {
    model: Model,
    palette: &'a mut Palette,
}

impl Kit<'_> {
    fn paint(&mut self, hex: u32) -> Result<u8> {
        self.palette.cell([(hex >> 16) as u8, (hex >> 8) as u8, hex as u8])
    }

    /// A solid of revolution about the line from `at` along unit `axis`:
    /// `profile` lists (distance along, radius), in order along. Where it
    /// turns sharply it creases.
    fn lathe(&mut self, at: Vec3, axis: Vec3, profile: &[(f32, f32)], hex: u32, material: u8) -> Result<()> {
        const SIDES: u16 = 24;
        let cell = self.paint(hex)?;
        let u = axis.any_orthonormal_vector();
        let v = axis.cross(u);
        let mut points: Vec<Vec2> = profile.iter().map(|&(t, r)| Vec2::new(t, r)).collect();
        points.dedup_by(|a, b| a.distance(*b) < 1e-6);
        // Each segment's normal in (along, out).
        let seg: Vec<Vec2> = points
            .windows(2)
            .map(|w| {
                let d = w[1] - w[0];
                Vec2::new(-d.y, d.x).normalize()
            })
            .collect();
        let mut ring = |p: Vec2, n: Vec2| -> Result<u16> {
            let first = u16::try_from(self.model.vertices.len())?;
            for k in 0..=SIDES {
                let a = f32::from(k) / f32::from(SIDES) * TAU;
                let out = u * a.cos() + v * a.sin();
                self.model.push(at + axis * p.x + out * p.y, axis * n.x + out * n.y, cell, material)?;
            }
            Ok(first)
        };
        // Pairs of rings, each a band of quads.
        let mut bands = Vec::new();
        let mut start = 0;
        for (i, &p) in points.iter().enumerate() {
            let before = i.checked_sub(1).map(|j| seg[j]);
            let after = seg.get(i).copied();
            match (before, after) {
                (Some(a), Some(b)) if a.dot(b) > 0.5 => {
                    let r = ring(p, (a + b).normalize())?;
                    bands.push((start, r));
                    start = r;
                }
                _ => {
                    if let Some(a) = before {
                        bands.push((start, ring(p, a)?));
                    }
                    if let Some(b) = after {
                        start = ring(p, b)?;
                    }
                }
            }
        }
        for (a, b) in bands {
            for k in 0..SIDES {
                let (a, b) = (a + k, b + k);
                self.model.indices.extend([a, b, a + 1, a + 1, b, b + 1]);
            }
        }
        Ok(())
    }

    /// The convex outline `shape` (in X and Y, either winding) extruded
    /// `depth` across Z about `z`, its edges bevelled by `bevel`.
    fn slab(&mut self, shape: &[[f32; 2]], z: f32, depth: f32, bevel: f32, hex: u32, material: u8) -> Result<()> {
        let cell = self.paint(hex)?;
        let outer: Vec<Vec2> = shape.iter().map(|&p| Vec2::from(p)).collect();
        let centre = outer.iter().sum::<Vec2>() / outer.len() as f32;
        let n = outer.len();
        // Each edge's outward normal.
        let normals: Vec<Vec2> = (0..n)
            .map(|i| {
                let d = outer[(i + 1) % n] - outer[i];
                let m = Vec2::new(d.y, -d.x).normalize();
                if m.dot(outer[i] - centre) < 0.0 { -m } else { m }
            })
            .collect();
        // The outline moved in by `bevel` square to every edge.
        let inner: Vec<Vec2> = (0..n)
            .map(|i| {
                let (a, b) = (normals[(i + n - 1) % n], normals[i]);
                outer[i] - (a + b) * bevel / (1.0 + a.dot(b))
            })
            .collect();
        let half = depth / 2.0;
        let at = |p: Vec2, dz: f32| Vec3::new(p.x, p.y, z + dz);
        let mut quads: Vec<[Vec3; 4]> = Vec::new();
        for i in 0..n {
            let j = (i + 1) % n;
            let side = half - bevel;
            quads.push([at(outer[i], -side), at(outer[j], -side), at(outer[j], side), at(outer[i], side)]);
            quads.push([at(outer[i], side), at(outer[j], side), at(inner[j], half), at(inner[i], half)]);
            quads.push([at(outer[i], -side), at(outer[j], -side), at(inner[j], -half), at(inner[i], -half)]);
        }
        let middle = Vec3::new(centre.x, centre.y, z);
        for q in quads {
            self.flat(&q, middle, cell, material)?;
        }
        for dz in [half, -half] {
            let cap: Vec<Vec3> = inner.iter().map(|&p| at(p, dz)).collect();
            self.flat(&cap, middle, cell, material)?;
        }
        Ok(())
    }

    /// A flat convex polygon facing away from `inside`.
    fn flat(&mut self, corners: &[Vec3], inside: Vec3, cell: u8, material: u8) -> Result<()> {
        let mut normal = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
        if normal.length() < 1e-9 {
            normal = (corners[2] - corners[0]).cross(corners[3 % corners.len()] - corners[0]);
        }
        let mut normal = normal.normalize_or(Vec3::Y);
        let mid = corners.iter().sum::<Vec3>() / corners.len() as f32;
        if normal.dot(mid - inside) < 0.0 {
            normal = -normal;
        }
        let first = u16::try_from(self.model.vertices.len())?;
        for &c in corners {
            self.model.push(c, normal, cell, material)?;
        }
        for k in 1..corners.len() as u16 - 1 {
            self.model.indices.extend([first, first + k, first + k + 1]);
        }
        Ok(())
    }

    /// A round tube `radius` thick along the smooth curve through `path`.
    fn tube(&mut self, path: &[Vec3], radius: f32, hex: u32, material: u8) -> Result<()> {
        const SIDES: usize = 12;
        const STEPS: usize = 8;
        let cell = self.paint(hex)?;
        // Catmull-Rom through the points, STEPS samples a span.
        let at = |i: isize| path[i.clamp(0, path.len() as isize - 1) as usize];
        let mut points = Vec::new();
        for i in 0..path.len() as isize - 1 {
            let (p0, p1, p2, p3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
            for s in 0..STEPS {
                let t = s as f32 / STEPS as f32;
                let (t2, t3) = (t * t, t * t * t);
                points.push(0.5 * (2.0 * p1 + (p2 - p0) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2 + (3.0 * p1 - p0 - 3.0 * p2 + p3) * t3));
            }
        }
        points.push(*path.last().ok_or("an empty path")?);
        let first = self.model.vertices.len();
        let mut normal = (points[1] - points[0]).normalize().any_orthonormal_vector();
        for (i, &p) in points.iter().enumerate() {
            let along = (points[(i + 1).min(points.len() - 1)] - points[i.saturating_sub(1)]).normalize();
            // Carried along so the rings don't twist.
            normal = (normal - along * normal.dot(along)).normalize();
            let binormal = along.cross(normal);
            for k in 0..=SIDES {
                let a = k as f32 / SIDES as f32 * TAU;
                let out = normal * a.cos() + binormal * a.sin();
                self.model.push(p + out * radius, out, cell, material)?;
            }
        }
        for i in 0..points.len() - 1 {
            for k in 0..SIDES {
                let a = (first + i * (SIDES + 1) + k) as u16;
                let b = a + (SIDES + 1) as u16;
                self.model.indices.extend([a, b, a + 1, a + 1, b, b + 1]);
            }
        }
        Ok(())
    }

    fn ball(&mut self, at: Vec3, radius: f32, hex: u32, material: u8) -> Result<()> {
        let profile: Vec<(f32, f32)> = (0..=10)
            .map(|i| {
                let a = i as f32 / 10.0 * PI;
                (radius * (1.0 - a.cos()), radius * a.sin())
            })
            .collect();
        self.lathe(at - Vec3::X * radius, Vec3::X, &profile, hex, material)
    }
}

/// A flamethrower, grip at the origin, nozzle along +X, about a metre long.
fn flamethrower(palette: &mut Palette) -> Result<Model> {
    const PAINT: u32 = 0x9c2b1d;
    const BRASS: u32 = 0xc89a3a;
    const IRON: u32 = 0x4a4a50;
    const DARK: u32 = 0x2a2a2e;
    const RUBBER: u32 = 0x1c1c1e;
    let mut k = Kit {
        model: Model::default(),
        palette,
    };
    // The pistol grip the hand closes on, raked back.
    k.slab(&[[-0.035, -0.1], [0.0, -0.105], [0.03, 0.03], [-0.012, 0.03]], 0.0, 0.032, 0.006, RUBBER, PLAIN)?;
    // Trigger guard.
    k.tube(
        &[
            Vec3::new(0.02, 0.025, 0.0),
            Vec3::new(0.035, -0.03, 0.0),
            Vec3::new(0.08, -0.03, 0.0),
            Vec3::new(0.09, 0.025, 0.0),
        ],
        0.005,
        DARK,
        METAL,
    )?;
    // Receiver and stock.
    k.slab(
        &[[-0.16, 0.025], [0.2, 0.025], [0.22, 0.06], [0.2, 0.125], [-0.13, 0.125], [-0.16, 0.095]],
        0.0,
        0.062,
        0.01,
        PAINT,
        METAL,
    )?;
    k.slab(
        &[[-0.42, -0.03], [-0.38, -0.04], [-0.15, 0.04], [-0.15, 0.11], [-0.42, 0.085]],
        0.0,
        0.045,
        0.008,
        DARK,
        PLAIN,
    )?;
    // Fuel tank slung under the barrel, capped round, with two bands and a gauge.
    let tank = Vec3::new(0.07, -0.035, 0.0);
    let mut profile = vec![(0.0, 0.0)];
    for i in 1..=6 {
        let a = i as f32 / 6.0 * PI / 2.0;
        profile.push((0.055 * (1.0 - a.cos()), 0.055 * a.sin()));
    }
    for i in 0..=6 {
        let a = i as f32 / 6.0 * PI / 2.0;
        profile.push((0.3 + 0.055 * a.sin(), 0.055 * a.cos()));
    }
    k.lathe(tank, Vec3::X, &profile, BRASS, METAL)?;
    for t in [0.08, 0.27] {
        k.lathe(
            tank + Vec3::X * t,
            Vec3::X,
            &[(0.0, 0.0), (0.0, 0.059), (0.0, 0.059), (0.018, 0.059), (0.018, 0.059), (0.018, 0.0)],
            DARK,
            METAL,
        )?;
    }
    let gauge = tank + Vec3::new(0.17, 0.0, 0.05);
    k.lathe(
        gauge,
        Vec3::Z,
        &[(0.0, 0.0), (0.0, 0.02), (0.0, 0.02), (0.014, 0.02), (0.014, 0.02), (0.014, 0.0)],
        IRON,
        METAL,
    )?;
    k.lathe(
        gauge + Vec3::Z * 0.0135,
        Vec3::Z,
        &[(0.0, 0.015), (0.001, 0.015), (0.001, 0.0)],
        0xece6d2,
        PLAIN,
    )?;
    // Feed hose from the tank's front up into the barrel.
    k.tube(
        &[
            tank + Vec3::X * 0.355,
            Vec3::new(0.46, -0.04, 0.0),
            Vec3::new(0.49, 0.02, 0.0),
            Vec3::new(0.47, 0.07, 0.0),
        ],
        0.013,
        RUBBER,
        PLAIN,
    )?;
    // Barrel with a finned heat shield, then the flared nozzle.
    let bore = Vec3::new(0.2, 0.075, 0.0);
    k.lathe(
        bore,
        Vec3::X,
        &[(0.0, 0.0), (0.0, 0.02), (0.0, 0.02), (0.42, 0.02), (0.42, 0.02), (0.42, 0.0)],
        IRON,
        METAL,
    )?;
    let mut fins = vec![(0.03, 0.0), (0.03, 0.028), (0.03, 0.028)];
    for i in 0..10 {
        let t = 0.04 + i as f32 * 0.024;
        fins.extend([
            (t, 0.028),
            (t, 0.036),
            (t, 0.036),
            (t + 0.008, 0.036),
            (t + 0.008, 0.036),
            (t + 0.008, 0.028),
            (t + 0.008, 0.028),
        ]);
    }
    fins.extend([(0.29, 0.028), (0.29, 0.028), (0.29, 0.0)]);
    k.lathe(bore, Vec3::X, &fins, 0x6c6c72, METAL)?;
    k.lathe(
        bore + Vec3::X * 0.4,
        Vec3::X,
        &[
            (0.0, 0.0),
            (0.0, 0.024),
            (0.0, 0.024),
            (0.05, 0.03),
            (0.08, 0.036),
            (0.08, 0.036),
            (0.08, 0.026),
            (0.08, 0.026),
            (0.06, 0.02),
            (0.06, 0.0),
        ],
        DARK,
        METAL,
    )?;
    // The pilot light under the nozzle, burning.
    k.tube(
        &[
            bore + Vec3::new(0.36, -0.02, 0.0),
            bore + Vec3::new(0.42, -0.04, 0.0),
            bore + Vec3::new(0.47, -0.04, 0.0),
        ],
        0.006,
        IRON,
        METAL,
    )?;
    k.ball(bore + Vec3::new(0.485, -0.04, 0.0), 0.012, 0xff9a2e, GLOW)?;
    // Carry handle over the receiver.
    k.tube(
        &[
            Vec3::new(-0.08, 0.12, 0.0),
            Vec3::new(-0.06, 0.17, 0.0),
            Vec3::new(0.08, 0.17, 0.0),
            Vec3::new(0.1, 0.12, 0.0),
        ],
        0.009,
        DARK,
        METAL,
    )?;
    Ok(k.model)
}
