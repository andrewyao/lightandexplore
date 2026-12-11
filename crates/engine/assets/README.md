# Assets

The build embeds `elves.bin` if it is here, else `figures.bin`
(`crates/engine/build.rs` decides). `crates/engine/src/figure.rs` describes
the byte layout of both.

## elves.bin (not committed)

The player figures the game ships with: an elf man and an elf woman from
Quaternius's Characters - Fantasy Races Kit (Standard), each bare and in
the Peasant and Ranger outfits from Quaternius's Modular Character Outfits
- Fantasy (Standard). The elves' licence, the Quaternius Asset License,
lets the game include them, but does not allow redistributing the assets
themselves. The outfits are CC0 1.0 (public domain), but they are baked
into the same file. This repository is public, so the baked file is
gitignored. Bake it locally before you build a release.
`scripts/deploy-web.sh` refuses to deploy without it.

It is format version 3. Each elf has three meshes on one skeleton: `Bare`
(body, hair, and eyes; the kit's horns are left out), `Peasant`, and
`Ranger`. A dressed mesh is the body with the triangles its garments cover
cut away, plus the garments. The outfits are modelled around a different
base body, so the bake moves each garment from that body's bind pose onto
the elf's, joint by joint. The Ranger's hood is left out, so the elf's
hair and ears show.

Each elf has one 2048 x 2048 texture atlas:

| Quarter      | Holds                                                          |
| ------------ | -------------------------------------------------------------- |
| top left     | the elf's body (1024 x 768), hair (512 x 256), eyes (256 x 256) |
| top right    | the Peasant texture, shrunk from 4096 x 4096                   |
| bottom left  | the Ranger texture, shrunk from 4096 x 4096                    |
| bottom right | free, for another outfit                                       |

The texture's alpha marks what takes the player's colour: the underwear,
the hair, the Peasant's linen shirt, and the Ranger's green tunic. Leather,
belts, buckles, and boots keep their own colours.

`scripts/fetch-elves.sh` downloads the three packs from itch.io (the free
Standard tiers), checks them against pinned hashes, caches them in
`target/quaternius`, and runs the bake. By hand, from the repository root,
with the three Quaternius downloads unzipped:

```sh
cargo run --release -p engine --example bake_figures -- \
    "Universal Animation Library[Standard]/Unreal-Godot/UAL1_Standard.glb" \
    "Universal Animation Library[Standard]/Unreal-Godot/UAL1_Standard_RM.glb" \
    "Modular Character Outfits - Fantasy[Standard]/Exports/glTF (Godot-Unreal)/Outfits" \
    "Characters - Fantasy Races Kit[Standard]/Exports/GLB (Godot-Unreal)/Elf_Male.glb" \
    "Characters - Fantasy Races Kit[Standard]/Exports/GLB (Godot-Unreal)/Elf_Female.glb" \
    crates/engine/assets/elves.bin
```

The in-place library file supplies the poses: Idle_Loop, Walk_Loop,
Jog_Fwd_Loop, Sprint_Loop, Jump_Loop, and the swimming loops Swim_Idle_Loop
and Swim_Fwd_Loop. The root-motion (`_RM`) file supplies the distance each
locomotion loop travels, and each swimming stroke. The bake reads
`{Male,Female}_{Peasant,Ranger}.gltf`, their `.bin` buffers, and
`T_{Peasant,Ranger}_BaseColor.png` from the outfits directory.

To check the figures, render the close-ups. Each outfit gets a front and a
back image of both elves standing, walking, sprinting, in the air, and
drawing a bow:

```sh
cargo run --release -p engine --example scene -- target/scene.png
```

## figures.bin

The fallback when `elves.bin` is missing, so a fresh clone builds and its
tests run. All of it is the work of Quaternius (<https://quaternius.com>),
released under CC0 1.0 (public domain), so it is committed.

- **Clips.** Universal Animation Library (Standard): Idle_Loop, Walk_Loop,
  Jog_Fwd_Loop, Sprint_Loop, and Jump_Loop, sampled at 30 Hz. It has no
  swimming loops, so its figures keep to their land gait in the water.
- **Characters.** Two textured human bodies, a man and a woman, rigged to the
  library's 65-joint skeleton, with 512 x 512 skin textures and a dark suit.
  They were recovered from the GLBs embedded in the 2026-11-29 morning
  release build. The source files are lost, so this file cannot be baked
  again. It is format version 1, which has no dye mask: the suit is found by
  colour when the file loads. It has no outfits, so a figure in any outfit
  is drawn in the suit.

## beasts.bin

The animals hiders become in the forest: a deer, a stag, a fox, and a
wolf, from Quaternius's Ultimate Animated Animal Pack
(<https://quaternius.com/packs/ultimateanimatedanimals.html>), released
under CC0 1.0 (public domain), so it is committed. Each animal keeps its
own skeleton and plays its own Idle, Walk, Gallop, and Gallop_Jump clips.
Each material's flat colour becomes one cell of a small palette texture,
with no dye mask. The bake turns each to face +Z with its feet on the
ground and scales it to a set height. It measures how far each loop
travels by how fast a planted hoof slides back.

`scripts/fetch-animals.sh` downloads the four GLBs from poly.pizza, checks
them against pinned hashes, and bakes them again.

## props.bin

The scenery models. A bush with and without flowers, three rocks, and a
mushroom, a fern, clover, and a plant for the forest floor are from
Quaternius's Stylized Nature MegaKit
(<https://poly.pizza/bundle/Stylized-Nature-MegaKit-T34GZFA0fm>), released
under CC0 1.0 (public domain), so it is committed. Each model keeps its own
mesh in metres; every base colour texture becomes one 512 x 512 layer of a
shared texture array, its alpha cutting the leaves out. The models' grey
vertex colours, baked shade, are kept per vertex. `crates/engine/src/model.rs`
describes the byte layout.

The trees, the clump of grass, the stump, and the fallen log are not from
the kit: the bake grows them, and paints their layers itself (bark, birch
bark, a cluster of leaves, a spray of needles, grass blades, and end
grain; `examples/bake_props/`), so they are ours, under the repository's
licence. Each tree is three variants of a birch, a broadleaf, and a spruce,
grown from a seed: wood as tapered tubes, and leaves as cards, three
crossed through one another to a cluster or laid along a spruce's boughs.
`cargo run --release -p engine --example trees -- out.png` shows them.

Drawn by the hundred underfoot, the kit's models are dense for their size,
so the bake simplifies the bushes, the mushroom, the fern, and the clover
to a triangle budget each (`~N` in the script), each texture layer to its
share so the bush keeps its flowers. Each tree also has a far twin, grown
from the same seed with only the trunk and first boughs as wood and one
bigger cluster of leaves where three would be, a quarter of the
triangles: the renderer draws it past 35 m and in the wider shadow maps.

`scripts/fetch-nature.sh` downloads the GLBs from poly.pizza, checks them
against pinned hashes, and bakes them again (`examples/bake_props/`).

## packs/

Each leg of the road can bring creatures of its own. Their bodies come in
packs, not in the build: the client fetches a leg's pack as the leg comes
near and drops it again once the leg has been left behind a while
(`crates/client/src/packs.rs`). Trunk copies this directory into `dist/packs`.

A pack is "LSPK", a u8 count, then per body its `engine::figure::Character`
name (u8 length, then the bytes), a u32 length, and an LSFG file of its own
skeleton, clips, and body, as in `beasts.bin`.

- **spider-cave.bin**: `Spider`, Quaternius's Spider
  (<https://poly.pizza/m/yRYJiAJyiM>), released under CC0 1.0 (public
  domain), so it is committed. Its front and back leg tips stand for feet,
  and its walk serves for the gallop too. Baked 1.1 m tall; the game
  scales it for spiderlings and the brood mother.

`scripts/fetch-packs.sh` downloads the models, checks them against pinned
hashes, and bakes the packs again (`examples/bake_figures.rs --pack`).
