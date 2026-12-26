//! lightandexplore `game`: the rules, the open world, and the whole sync
//! protocol, with no I/O.
//!
//! - `geom`       ground-plane vectors, footprints, the yaw convention.
//! - `rng`        a seeded PCG32. The only source of randomness.
//! - `world`      the endless chunked world, the road and its towns.
//! - `content`    the world's tuning tables, read from `content/*.ron`.
//! - `stats`      classes, attributes, skills, and `derive`.
//! - `item`       gear, potions, materials, and forging.
//! - `beast`      the animals and their numbers.
//! - `model`      ids, `Input`, and what snapshots carry.
//! - `physics`    one fixed step, shared by room, bots, and prediction.
//! - `save`       what a browser keeps between visits, and its checks.
//! - `authority`  the server half. `Room`: membership, parties, the tick.
//! - `combat`     blows, shots, skills, death.
//! - `errand`     each leg's objective: escort, herd, or cargo.
//! - `brain`      bot heroes and beasts.
//! - `replica`    the client half. Prediction and interpolation.
//! - `rooms`      the room list's shape and the cap on running rooms.
//! - `wire`       the byte format both halves speak. Shells see `Frame` only.
//!
//! `Room` and `Replica` are plain structs with `&mut self` methods, so a
//! whole session runs headlessly in a test. No tokio, no wasm-bindgen, no
//! clock, no OS randomness.

mod actor;
mod authority;
pub mod beast;
mod brain;
mod combat;
pub mod content;
pub mod errand;
pub mod footwork;
pub mod geom;
pub mod item;
pub mod model;
pub mod physics;
mod replica;
mod rng;
pub mod rooms;
pub mod save;
pub mod stats;
mod wire;
pub mod world;

pub use authority::{FIRST_PLAYER, GIVE_REACH, MAX_PARTY, MAX_PLAYERS, RUSH_ARRIVE, Room, Step, To, VIEW, recruit_fee};
pub use geom::{Aabb2, Footprint, Vec2, Vec3};
pub use model::{
    ActorId, ActorState, Body, ConnId, Event, FlightView, Input, Look, LootKind, LootView, Member, PartyView, Request, Sheet, TICK_HZ, Tick, Vitals, flag,
};
pub use replica::{Replica, ViewState};
pub use wire::{Action, Frame, MAX_CLIENT_FRAME, NewHero, Ware, Way, WireError};
