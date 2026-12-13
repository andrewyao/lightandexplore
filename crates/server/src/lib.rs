//! The room server: lightrooms' tokio + axum shell around `game::Room`.
//! `GET /ws/{room}` upgrades to a WebSocket, `GET /rooms` is the room
//! list as JSON, and everything else is served from the client's `dist`.
//! `content` reads the world's content from disk, for editing it live.

pub mod content;

pub use lightrooms::server::{Config, HELLO_TIMEOUT, IDLE_TIMEOUT, room};

pub type Server = lightrooms::server::Server<game::Room>;
