//! A real server on 127.0.0.1:0 and native `Replica` clients over WebSocket.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use futures_util::{FutureExt, SinkExt, StreamExt};
use game::stats::Class;
use game::{Action, Frame, NewHero, Replica, Vec2, Way};
use server::{Config, Server};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn start() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    Server::start(listener, Config::new("no-dist".into()))
        .await
        .unwrap()
}

struct Client {
    rep: Replica,
    ws: Ws,
    epoch: Instant,
    notices: Vec<String>,
}

impl Client {
    async fn connect(addr: SocketAddr, name: &str, class: Class) -> Client {
        let mut ws = connect_async(format!("ws://{addr}/ws/party-room"))
            .await
            .unwrap()
            .0;
        let hello = Replica::hello(name, NewHero { class, female: true }, None, None, None);
        ws.send(binary(&hello)).await.unwrap();
        let welcome = loop {
            match ws.next().await {
                Some(Ok(Message::Binary(b))) => break b,
                Some(Ok(_)) => continue,
                other => panic!("expected a welcome, got {other:?}"),
            }
        };
        Client {
            rep: Replica::new(&welcome).unwrap(),
            ws,
            epoch: Instant::now(),
            notices: Vec::new(),
        }
    }

    fn now(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64() * 1000.0
    }

    async fn send(&mut self, f: &Frame) {
        self.ws.send(binary(f)).await.unwrap();
    }

    async fn drain(&mut self) {
        while let Some(msg) = self.ws.next().now_or_never() {
            match msg {
                Some(Ok(Message::Binary(b))) => {
                    let now = self.now();
                    self.rep.receive(&b, now).unwrap();
                    self.notices.extend(self.rep.take_notices());
                }
                Some(Ok(_)) => {}
                other => panic!("socket ended: {other:?}"),
            }
        }
    }
}

fn binary(f: &Frame) -> Message {
    Message::Binary(f.as_bytes().to_vec().into())
}

/// Every 50 ms: apply what arrived, then check `done`.
async fn until(clients: &mut [&mut Client], secs: u64, done: impl Fn(&[&mut Client]) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        tokio::time::sleep(Duration::from_millis(50)).await;
        for c in clients.iter_mut() {
            c.drain().await;
            if let Some(f) = c.rep.input(Vec2::ZERO, 0.0, false, 0, false) {
                c.send(&f).await;
            }
        }
        if done(clients) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out after {secs} s");
    }
}

#[tokio::test]
async fn a_newcomer_joins_the_hosts_party_once_approved() {
    let server = start().await;
    let mut host = Client::connect(server.addr(), "Host", Class::Fighter).await;
    let mut guest = Client::connect(server.addr(), "Guest", Class::Healer).await;
    let (h, g) = (host.rep.you(), guest.rep.you());
    until(&mut [&mut host, &mut guest], 10, |c| {
        let v = c[0].rep.view(c[0].now());
        v.map.len() >= 49 && v.me.is_some() && v.roster.len() == 2
    })
    .await;
    assert!(host.rep.view(host.now()).is_host());

    guest.send(&Replica::act(Action::Ask { to: h, way: Way::Teleport })).await;
    until(&mut [&mut host, &mut guest], 5, |c| {
        c[0].rep
            .view(c[0].now())
            .party
            .is_some_and(|p| p.requests.iter().any(|r| r.who == g))
    })
    .await;
    host.send(&Replica::act(Action::Decide { who: g, accept: true }))
        .await;
    until(&mut [&mut host, &mut guest], 5, |c| {
        let v = c[1].rep.view(c[1].now());
        let near = v.me.zip(v.actor(h)).is_some_and(|(me, host)| me.body.pos.distance(host.body.pos) < 2.5);
        v.party.is_some_and(|p| p.leader == h && p.members.contains(&g)) && near
    })
    .await;
    assert!(guest.notices.iter().any(|n| n.contains("joined")));
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn an_approved_player_runs_to_the_one_they_asked_for() {
    let server = start().await;
    let mut host = Client::connect(server.addr(), "Host", Class::Fighter).await;
    let mut guest = Client::connect(server.addr(), "Guest", Class::Healer).await;
    let (h, g) = (host.rep.you(), guest.rep.you());
    until(&mut [&mut host, &mut guest], 10, |c| {
        let v = c[1].rep.view(c[1].now());
        v.me.is_some() && v.actor(h).is_some() && v.roster.len() == 2
    })
    .await;

    guest.send(&Replica::act(Action::Ask { to: h, way: Way::Run })).await;
    until(&mut [&mut host, &mut guest], 5, |c| {
        c[0].rep
            .view(c[0].now())
            .party
            .is_some_and(|p| p.requests.iter().any(|r| r.who == g && r.way == Way::Run))
    })
    .await;
    host.send(&Replica::act(Action::Decide { who: g, accept: true }))
        .await;
    until(&mut [&mut host, &mut guest], 5, |c| {
        let v = c[1].rep.view(c[1].now());
        let (Some(me), Some(them)) = (v.me, v.actor(h)) else {
            return false;
        };
        me.body.pos.distance(them.body.pos) <= game::RUSH_ARRIVE + 0.5
            && !me.rushing()
            && c[1].notices.iter().any(|n| n == "You reach Host.")
    })
    .await;
    server.shutdown().await.unwrap();
}
