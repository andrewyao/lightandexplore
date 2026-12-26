# Every gate a commit must pass.
check: test clippy wasm web

test:
    cargo test --workspace

clippy:
    cargo clippy --workspace --all-targets -- -D warnings
    cargo clippy -p client --target wasm32-unknown-unknown -- -D warnings

wasm:
    cargo check -p game -p art -p client --target wasm32-unknown-unknown

web:
    cd crates/client && trunk build

# The HUD on phones and tablets, tapped in a headless Chrome. Needs Node 22
# and Chrome (CHROME names another one); screenshots go to the folder given.
hud shots="": web
    cargo build -p server
    node scripts/check-hud.mjs {{shots}}

serve:
    cd crates/client && trunk build --release && cd ../.. && cargo run -p server

# Build against ../lightrender instead of the pinned rev (not committed).
link:
    mkdir -p .cargo
    printf '[patch."https://github.com/andrewyao/lightrender"]\nlightrender = { path = "../lightrender/crates/lightrender" }\nlightrooms = { path = "../lightrender/crates/lightrooms" }\nlightmath = { path = "../lightrender/crates/lightmath" }\nlightaudio = { path = "../lightrender/crates/lightaudio" }\n' > .cargo/config.toml

# Back to the pinned rev.
unlink:
    rm -f .cargo/config.toml
