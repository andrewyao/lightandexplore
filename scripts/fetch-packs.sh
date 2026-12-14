#!/usr/bin/env bash
# Downloads the models the legs' creature packs in crates/art/assets/packs
# are baked from, checks them against pinned hashes, and runs the bakes.
#
# The game fetches a leg's pack as the leg comes near and drops it after
# (crates/client/src/packs.rs), so each pack holds one leg's creatures.
#
# - spider-cave.bin: Quaternius's Spider, released under CC0 1.0 (public
#   domain), as poly.pizza hosts it (https://poly.pizza/m/yRYJiAJyiM).
#
# Being public domain, the baked packs are committed; this script is only
# needed to bake them again.
#
# Needs curl and shasum.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CACHE="${LIGHTGLTS:-$HOME/lightglts}/quaternius-packs"
OUT="$ROOT/crates/art/assets/packs"

# name, poly.pizza file, sha256.
MODELS=(
  "spider|4259fbdb-afb5-4d40-9108-363625dd6b6e|d759e35f6cf5adc7eb7e3f70135cd2a808787fc36337a523015592ba840ccd6d"
)

sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }

mkdir -p "$CACHE" "$OUT"
for model in "${MODELS[@]}"; do
  IFS='|' read -r name file want <<<"$model"
  glb="$CACHE/$name.glb"
  if [[ -f "$glb" && "$(sha256 "$glb")" == "$want" ]]; then
    echo "==> Have $name"
  else
    echo "==> Downloading $name"
    curl -fL --progress-bar -o "$glb.part" "https://static.poly.pizza/$file.glb"
    mv "$glb.part" "$glb"
    got="$(sha256 "$glb")"
    if [[ "$got" != "$want" ]]; then
      echo "error: $name has sha256 $got, expected $want" >&2
      exit 1
    fi
  fi
done

# Character=model=metres tall@rig profile, as bake_figures --pack takes them.
echo "==> Baking $OUT/spider-cave.bin"
(cd "$ROOT" && cargo run --release -p art --example bake_figures -- --pack \
  "$OUT/spider-cave.bin" "Spider=$CACHE/spider.glb=1.1@spider")
