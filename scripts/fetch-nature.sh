#!/usr/bin/env bash
# Downloads the models crates/art/assets/props.bin is baked from, checks
# them against pinned hashes, and runs the bake.
#
# They are from Quaternius's Stylized Nature MegaKit, released under CC0 1.0
# (public domain), as poly.pizza hosts them one model at a time
# (https://poly.pizza/bundle/Stylized-Nature-MegaKit-T34GZFA0fm).
# Being public domain, the baked props.bin is committed; this script is only
# needed to bake it again.
#
# Needs curl and shasum.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CACHE="${LIGHTGLTS:-$HOME/lightglts}/quaternius-nature"
OUT="$ROOT/crates/art/assets/props.bin"

# file, poly.pizza id, sha256.
MODELS=(
  "bush2|af83abca-9b41-4229-9652-e336a5f5eaba|a7f0e022aa77a70a4681d4d435ddada1992b36f32c762cf6c3d0cab794dcf13a"
  "rock1|aaf0aaa7-c244-430a-908b-2ac57567d81c|c2ab966f16264b4e77de53b61a8a310028eb0a0a74ee40603dba7cf23ca3f322"
  "rock2|be5fef3a-4fa1-4d08-b2d4-82e02284588d|99881282aa8ee2bc89ac782911b90909c84e33d693c3a9c2ef5085f1d8214ffe"
  "rock3|73b7e249-300d-4d4b-9c31-a610b8a1ffec|65b04ecd64ef97ce53d2143d26aeb54c23609e7a98a6264d2ea561938cfd246e"
  "mushroom|abade6e4-375f-457a-898e-66644673f54e|1fb94fcb913b9971e441c30799d8a60ff8277f1c0e2488bfcb7dcc9a25e4c4af"
  "fern|f94d836f-4eb4-4db0-aa53-3ecdddffa527|800c02671b865fd3f524a58fa72b498185a8f43dfe627ef546092027ee73d468"
  "clover|b03d60f5-bcfa-487b-9064-65f3b0f8ad6b|d3790041b2f1fb383fdccc840a1a4c4462d86ccafbf43b471992be8c68f496ff"
  "plant|35b5f5ed-871c-4b5b-8c92-80c06138d5b1|133117ea9c4e6b35ec5085ba73cd66a43e6befe31885f68fda359fa504b75d2d"
)

sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }

mkdir -p "$CACHE"
for model in "${MODELS[@]}"; do
  IFS='|' read -r name id want <<<"$model"
  glb="$CACHE/$name.glb"
  if [[ -f "$glb" && "$(sha256 "$glb")" == "$want" ]]; then
    echo "==> Have $name"
  else
    echo "==> Downloading $name"
    curl -fL --progress-bar -o "$glb.part" "https://static.poly.pizza/$id.glb"
    mv "$glb.part" "$glb"
    got="$(sha256 "$glb")"
    if [[ "$got" != "$want" ]]; then
      echo "error: $name has sha256 $got, expected $want" >&2
      exit 1
    fi
  fi
done

# In `art::Model::ALL` order. The plain bush is the flowering one
# without its flowers. `@NAME` is a model the bake makes itself. `~N`
# simplifies a model to N triangles: the kit's are dense for what draws
# by the hundred underfoot.
echo "==> Baking $OUT"
(cd "$ROOT" && cargo run --release -p art --example bake_props -- \
  @birch-0 @birch-1 @birch-2 @broadleaf-0 @broadleaf-1 @broadleaf-2 \
  @spruce-0 @spruce-1 @spruce-2 \
  "$CACHE/bush2.glb=bush!Flowers~400" "$CACHE/bush2.glb=flowerbush~600" \
  "$CACHE/rock1.glb" "$CACHE/rock2.glb" "$CACHE/rock3.glb" \
  @grass \
  "$CACHE/mushroom.glb~320" "$CACHE/fern.glb~140" "$CACHE/clover.glb~150" "$CACHE/plant.glb" \
  @stump @log \
  @birch-0-far @birch-1-far @birch-2-far @broadleaf-0-far @broadleaf-1-far @broadleaf-2-far \
  @spruce-0-far @spruce-1-far @spruce-2-far \
  "$OUT")
