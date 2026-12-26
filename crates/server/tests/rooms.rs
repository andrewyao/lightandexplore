//! The room list, and who a room or the server turns away, over real
//! sockets.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use game::rooms::{Listing, MAX_ROOMS, TurnedAway, turned_away};
use game::stats::Class;
use game::{Frame, MAX_PLAYERS, NewHero, Replica};
use server::{Config, Server};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

const SOON: Duration = Duration::from_secs(5);

async fn start() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    Server::start(listener, Config::new(PathBuf::from("no-dist"))).await.unwrap()
}

async fn send(ws: &mut Ws, f: &Frame) {
    ws.send(Message::Binary(f.as_bytes().to_vec().into())).await.unwrap();
}

/// Says hello to `room` and returns the socket and its first frame.
async fn knock(addr: SocketAddr, room: &str, name: &str) -> (Ws, Vec<u8>) {
    let mut ws = connect_async(format!("ws://{addr}/ws/{room}")).await.unwrap().0;
    let hero = NewHero {
        class: Class::Fighter,
        female: false,
    };
    send(&mut ws, &Replica::hello(name, hero, None, None, None)).await;
    let first = timeout(SOON, async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Binary(b))) => break b.to_vec(),
                Some(Ok(_)) => {}
                other => panic!("expected a first frame, got {other:?}"),
            }
        }
    })
    .await
    .unwrap();
    (ws, first)
}

/// `knock`, welcomed.
async fn join(addr: SocketAddr, room: &str, name: &str) -> Ws {
    let (ws, first) = knock(addr, room, name).await;
    Replica::new(&first).expect("a welcome");
    ws
}

async fn closes(ws: &mut Ws) {
    timeout(SOON, async { while let Some(Ok(_)) = ws.next().await {} }).await.expect("the server closes the socket");
}

/// `GET /rooms`, parsed.
async fn listing(addr: SocketAddr) -> Listing {
    let mut tcp = TcpStream::connect(addr).await.unwrap();
    let req = format!("GET /rooms HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    tcp.write_all(req.as_bytes()).await.unwrap();
    let mut raw = String::new();
    tcp.read_to_string(&mut raw).await.unwrap();
    let (head, body) = raw.split_once("\r\n\r\n").expect("a response");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    serde_json::from_str(body).unwrap()
}

async fn until_listed(addr: SocketAddr, done: impl Fn(&Listing) -> bool) {
    timeout(SOON, async {
        while !done(&listing(addr).await) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the list never got there");
}

#[tokio::test]
async fn a_full_room_turns_the_next_player_away_but_the_server_still_has_rooms() {
    let server = start().await;
    let addr = server.addr();
    let mut held = Vec::new();
    for _ in 0..MAX_PLAYERS {
        held.push(join(addr, "room-0427", "P").await);
    }
    until_listed(addr, |l| l.rooms.first().is_some_and(|r| usize::from(r.summary.players) == MAX_PLAYERS)).await;

    let (mut late, first) = knock(addr, "room-0427", "Late").await;
    assert_eq!(turned_away(&first), Some(TurnedAway::RoomFull));
    closes(&mut late).await;

    let l = listing(addr).await;
    assert!(!l.full);
    assert_eq!(l.rooms.len(), 1);
    join(addr, "den", "Late").await;
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn past_the_limit_a_new_room_is_refused_but_a_running_one_takes_joins() {
    let server = start().await;
    let addr = server.addr();
    let mut held = Vec::new();
    for i in 0..MAX_ROOMS {
        held.push(join(addr, &format!("r{i}"), "P").await);
    }
    assert!(listing(addr).await.full);
    let (_late, first) = knock(addr, "one-more", "Late").await;
    assert_eq!(turned_away(&first), Some(TurnedAway::ServerFull));
    join(addr, "r0", "Late").await;
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn the_last_player_out_ends_the_room_and_its_link_opens_it_again() {
    let server = start().await;
    let addr = server.addr();
    let mut ann = join(addr, "den", "Ann").await;
    let mut ben = join(addr, "den", "Ben").await;
    until_listed(addr, |l| l.rooms.first().is_some_and(|r| r.summary.players == 2)).await;

    send(&mut ann, &Replica::leave()).await;
    closes(&mut ann).await;
    until_listed(addr, |l| l.rooms.first().is_some_and(|r| r.summary.host.as_deref() == Some("Ben"))).await;
    send(&mut ben, &Replica::leave()).await;
    closes(&mut ben).await;
    until_listed(addr, |l| l.rooms.is_empty()).await;

    join(addr, "den", "Cy").await;
    until_listed(addr, |l| l.rooms.first().is_some_and(|r| r.name == "den" && r.summary.players == 1)).await;
    server.shutdown().await.unwrap();
}
