#!/usr/bin/env bash
# Downloads the three free Quaternius packs that crates/art/assets/elves.bin
# is baked from, checks them against pinned hashes, and runs the bake.
#
# The packs are "name your own price" on itch.io; this takes the free
# "No thanks, just take me to the downloads" path, the same requests the
# page's own buttons make. The Quaternius Asset License forbids
# redistributing the Fantasy Races assets, so the zips stay in
# ~/lightglts/quaternius (cached across runs) and elves.bin stays gitignored.
#
# Needs curl, unzip, and shasum.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CACHE="${LIGHTGLTS:-$HOME/lightglts}/quaternius"
OUT="$ROOT/crates/art/assets/elves.bin"
UA="Mozilla/5.0 (lightandseek asset fetch)"

# itch.io slug, file name, sha256 of the zip the current elves.bin was baked from.
PACKS=(
  "universal-animation-library|Universal Animation Library[Standard].zip|cc73fc4e495b82958207316596317a3f40b9fa38065bde1027937452da537724"
  "characters-fantasy-races|Characters - Fantasy Races Kit[Standard].zip|c9cba9bc0e4ef9a06026c5454eaa9bdce7bccf88211fda843cbe34c1eff67bcd"
  "modular-character-outfits-fantasy|Modular Character Outfits - Fantasy[Standard].zip|c3468b18871cc8c8f05ab14df7712baf22cb9f389cbd870babf130e595187f70"
)

sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }

# fetch SLUG NAME DEST: one file from a free itch.io pack by Quaternius.
fetch() {
  local game="https://quaternius.itch.io/$1" name="$2" dest="$3"
  local jar page csrf dl_page upload_id url
  jar="$(mktemp)"
  page="$(curl -fsS -A "$UA" -c "$jar" "$game")"
  csrf="$(sed -n 's/.*<meta name="csrf_token" value="\([^"]*\)".*/\1/p' <<<"$page" | head -1)"
  [[ -n "$csrf" ]] || { echo "error: no csrf token on $game" >&2; return 1; }

  # The pack page hides its uploads; the download page it links to lists them.
  dl_page="$(curl -fsS -A "$UA" -b "$jar" -X POST --data-urlencode "csrf_token=$csrf" \
    "$game/download_url" | sed -n 's/.*"url":"\([^"]*\)".*/\1/p' | sed 's|\\/|/|g')"
  [[ -n "$dl_page" ]] || { echo "error: $game gave no download page" >&2; return 1; }
  upload_id="$(curl -fsS -A "$UA" -b "$jar" "$dl_page" \
    | awk -v RS='data-upload_id="' -v t="title=\"$name\"" 'NR > 1 && index($0, t) { sub(/".*/, ""); print; exit }')"
  [[ -n "$upload_id" ]] || { echo "error: no upload named '$name' on $game" >&2; return 1; }

  # Answers with a signed storage URL that expires within a minute, as the
  # top-level "url", first or last: the download lightbox nested beside it
  # has "url"s of its own.
  url="$(curl -fsS -A "$UA" -b "$jar" -X POST --data-urlencode "csrf_token=$csrf" \
    "$game/file/$upload_id?source=view_game&as_props=1&after_download_lightbox=true" \
    | sed -n -e 's/^{"url":"\([^"]*\)".*/\1/p' -e 's/.*,"url":"\([^"]*\)"}$/\1/p' \
    | head -1 | sed 's|\\/|/|g')"
  rm -f "$jar"
  [[ -n "$url" ]] || { echo "error: no file URL for '$name'" >&2; return 1; }

  echo "==> Downloading $name"
  curl -fL --progress-bar -o "$dest.part" "$url"
  mv "$dest.part" "$dest"
}

mkdir -p "$CACHE"
for pack in "${PACKS[@]}"; do
  IFS='|' read -r slug name want <<<"$pack"
  zip="$CACHE/$name"
  if [[ -f "$zip" && "$(sha256 "$zip")" == "$want" ]]; then
    echo "==> Have $name"
    continue
  fi
  fetch "$slug" "$name" "$zip"
  got="$(sha256 "$zip")"
  if [[ "$got" != "$want" ]]; then
    echo "error: $name has sha256 $got, expected $want" >&2
    echo "       Quaternius may have updated the pack. Bake from it, check the figures" >&2
    echo "       (cargo run -p client --example scenes), then update the hash in $0." >&2
    exit 1
  fi
done

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
UAL="Universal Animation Library[Standard]/Unreal-Godot"
ELF="Characters - Fantasy Races Kit[Standard]/Exports/GLB (Godot-Unreal)"
OUTFITS="Modular Character Outfits - Fantasy[Standard]/Exports/glTF (Godot-Unreal)/Outfits"
# Whole archives: unzip reads the brackets in member names as a pattern.
unzip -q -d "$WORK" "$CACHE/Universal Animation Library[Standard].zip"
unzip -q -d "$WORK" "$CACHE/Characters - Fantasy Races Kit[Standard].zip"
# Only the glTF outfits and their colour textures, not the FBX exports,
# the modular parts, or the normal and roughness maps. A leading `*`
# stands in for the bracketed top directory.
unzip -q -d "$WORK" "$CACHE/Modular Character Outfits - Fantasy[Standard].zip" \
  '*/glTF (Godot-Unreal)/Outfits/*_Peasant.*' \
  '*/glTF (Godot-Unreal)/Outfits/*_Ranger.*' \
  '*/glTF (Godot-Unreal)/Outfits/T_Peasant_BaseColor.png' \
  '*/glTF (Godot-Unreal)/Outfits/T_Ranger_BaseColor.png'

echo "==> Baking $OUT"
(cd "$ROOT" && cargo run --release -p art --example bake_figures -- \
  "$WORK/$UAL/UAL1_Standard.glb" \
  "$WORK/$UAL/UAL1_Standard_RM.glb" \
  "$WORK/$OUTFITS" \
  "$WORK/$ELF/Elf_Male.glb" \
  "$WORK/$ELF/Elf_Female.glb" \
  "$OUT")
