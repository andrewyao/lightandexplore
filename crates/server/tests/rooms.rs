//! The room list, and who a room or the server turns away, over real
//! sockets.

use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use game::item::Potion;
use game::rooms::{Listing, MAX_ROOMS, TurnedAway, turned_away};
use game::save::CharacterSave;
use game::stats::Class;
use game::{Action, ActorId, Frame, MAX_PLAYERS, NewHero, Replica};
use server::{Config, Server};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

const SOON: Duration = Duration::from_secs(5);

/// Held by the tests that run many rooms, so they do not slow each other
/// until a socket is dropped.
static MANY_ROOMS: Mutex<()> = Mutex::const_new(());

async fn start() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    Server::start(listener, Config::new(PathBuf::from("no-dist"))).await.unwrap()
}

async fn send(ws: &mut Ws, f: &Frame) {
    ws.send(Message::Binary(f.as_bytes().to_vec().into())).await.unwrap();
}

async fn next_frame(ws: &mut Ws) -> Vec<u8> {
    timeout(SOON, async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Binary(b))) => break b.to_vec(),
                Some(Ok(_)) => {}
                other => panic!("expected a frame, got {other:?}"),
            }
        }
    })
    .await
    .unwrap()
}

/// Says `hello` to `room` and returns the socket and its first frame.
async fn greet(addr: SocketAddr, room: &str, hello: &Frame) -> (Ws, Vec<u8>) {
    let mut ws = connect_async(format!("ws://{addr}/ws/{room}")).await.unwrap().0;
    send(&mut ws, hello).await;
    let first = next_frame(&mut ws).await;
    (ws, first)
}

/// A newcomer's `greet`.
async fn knock(addr: SocketAddr, room: &str, name: &str) -> (Ws, Vec<u8>) {
    let hero = NewHero {
        class: Class::Fighter,
        female: false,
    };
    greet(addr, room, &Replica::hello(name, hero, None, None, None)).await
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
    let _alone = MANY_ROOMS.lock().await;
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

/// A player as their browser remembers them between visits.
struct Player {
    name: String,
    save: CharacterSave,
    id: Option<ActorId>,
}

impl Player {
    /// Heroes told apart by class and purse.
    fn new(i: usize) -> Player {
        let mut save = CharacterSave::new(Class::ALL[i % Class::ALL.len()], false);
        save.pack.gold = 100 + i as u32;
        Player {
            name: format!("P{i}"),
            save,
            id: None,
        }
    }

    async fn enter(&mut self, addr: SocketAddr, room: &str) -> (Ws, Replica) {
        let hero = NewHero {
            class: self.save.class,
            female: false,
        };
        let (ws, first) = greet(addr, room, &Replica::hello(&self.name, hero, Some(self.save.clone()), None, self.id)).await;
        let replica = Replica::new(&first).expect("a welcome");
        self.id = Some(replica.you());
        (ws, replica)
    }

    /// Drinks a potion, which has the room send this player's hero to save.
    async fn saves_their_own_hero(&self, ws: &mut Ws, replica: &mut Replica) {
        send(ws, &Replica::act(Action::Drink(Potion::Health))).await;
        let save = loop {
            replica.receive(&next_frame(ws).await, 0.0).unwrap();
            if let Some(save) = replica.take_save() {
                break save;
            }
        };
        assert_eq!(
            (save.class, save.pack.gold),
            (self.save.class, self.save.pack.gold),
            "{} was handed another hero",
            self.name
        );
    }
}

/// `away` players leave a room empty, so it closes. A friend opens its link,
/// which starts the room again, and then the players come back.
async fn return_to_a_reopened_room(addr: SocketAddr, away: usize) {
    let room = format!("away-{away}");
    let mut players: Vec<Player> = (0..away).map(Player::new).collect();
    let mut sockets = Vec::new();
    for p in &mut players {
        sockets.push(p.enter(addr, &room).await.0);
    }
    for ws in &mut sockets {
        send(ws, &Replica::leave()).await;
        closes(ws).await;
    }
    until_listed(addr, |l| l.rooms.iter().all(|r| r.name != room)).await;

    let friend = Player::new(away);
    let mut seats = Vec::new();
    // The friend, then the players, last out first back.
    for mut p in [friend].into_iter().chain(players.into_iter().rev()) {
        let (ws, replica) = p.enter(addr, &room).await;
        seats.push((p, ws, replica));
    }
    let ids: BTreeSet<_> = seats.iter().map(|(p, ..)| p.id).collect();
    assert_eq!(ids.len(), away + 1, "two players share a seat");
    for (p, ws, replica) in &mut seats {
        p.saves_their_own_hero(ws, replica).await;
    }
}

#[tokio::test]
async fn players_keep_their_own_heroes_in_a_room_that_closed_and_was_opened_again_by_a_friend() {
    let _alone = MANY_ROOMS.lock().await;
    let server = start().await;
    let addr = server.addr();
    tokio::join!(
        return_to_a_reopened_room(addr, 1),
        return_to_a_reopened_room(addr, 3),
        return_to_a_reopened_room(addr, MAX_PLAYERS - 1),
    );
    server.shutdown().await.unwrap();
}
