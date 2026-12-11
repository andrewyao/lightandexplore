//! `PORT` (default 8080) and `LIGHTEXPLORE_DIST` (default `crates/client/dist`).
//! `PORT=0` picks a free port and logs it. `LIGHTEXPLORE_CONTENT`, a
//! directory like `crates/game/content`, generates the world from its files
//! in place of the built-in ones, and picks up edits to them as it runs.

use std::env;
use std::path::PathBuf;

use server::{Config, Server};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    tracing_subscriber::fmt().init();
    let port: u16 = match env::var("PORT") {
        Ok(p) => p
            .parse()
            .map_err(|_| std::io::Error::other(format!("PORT is not a port: {p}")))?,
        Err(_) => 8080,
    };
    if let Ok(dir) = env::var("LIGHTEXPLORE_CONTENT") {
        server::content::watch(PathBuf::from(&dir)).map_err(std::io::Error::other)?;
        tracing::info!("content from {dir}");
    }
    let dist = env::var("LIGHTEXPLORE_DIST").unwrap_or("crates/client/dist".into());
    let listener = TcpListener::bind(("0.0.0.0", port)).await?;
    let server = Server::start(listener, Config::new(PathBuf::from(dist))).await?;
    tokio::signal::ctrl_c().await?;
    server.shutdown().await
}
