//! The sync shell: one WebSocket per attempt, binary `game` frames, and a
//! fresh `Replica` per socket.
//!
//! The first frame on each socket is the room's Welcome, which builds the
//! replica. Every Hello after the first carries the id the room gave this
//! tab, kept in `sessionStorage` so a reload resumes the same avatar while a
//! second tab of the same room joins as a new player. A duplicated tab copies
//! that storage, so when the room says another socket took the player over,
//! this tab drops the id and rejoins as someone new instead of taking it back.
//! It does the same when a room that started over lets it into someone else's
//! seat (`client::seat`), before it has read, or saved, any of their hero.

use client::seat::Seat;
use game::rooms::{TurnedAway, turned_away};
use game::{ActorId, Frame, NewHero, Replica, Tick, WireError};
pub use lightrooms::client::{Socket, go_home, rooms_url, url};
use lightrooms::client::{Link, Resume};

/// This game's keys in `sessionStorage`.
const APP: &str = "lightandexplore";

/// How long a tab that had a seat keeps trying a full room. Its old hero
/// may hold the last place, and goes after the room's 10 s grace.
const FULL_RETRY_MS: f64 = 15_000.0;

/// The seat kept for a reload, beside the bare id that pages from before
/// seats read.
fn load_seat(room: &str, name: &str) -> Option<Seat> {
    let id = ActorId(Resume::new(APP, room).load()?);
    let seat = session_storage()
        .and_then(|s| s.get_item(&seat_key(room)).ok()?)
        .and_then(|json| serde_json::from_str::<Seat>(&json).ok());
    match seat {
        Some(s) => s.is_for(id, name).then_some(s),
        // An older page's id says nothing of its room.
        None => Seat::is_unique(id).then(|| Seat::new(id, name, Tick(0), 0.0)),
    }
}

fn save_seat(room: &str, seat: &Seat) {
    Resume::new(APP, room).save(seat.id().0);
    if let (Some(s), Ok(json)) = (session_storage(), serde_json::to_string(seat)) {
        let _ = s.set_item(&seat_key(room), &json);
    }
}

fn forget_seat(room: &str) {
    Resume::new(APP, room).forget();
    if let Some(s) = session_storage() {
        let _ = s.remove_item(&seat_key(room));
    }
}

fn seat_key(room: &str) -> String {
    format!("{APP}.seat.{room}")
}

fn session_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.session_storage().ok().flatten()
}

/// Leaves a line for the home page to show once.
pub fn leave_notice(text: &str) {
    lightrooms::client::leave_notice(APP, text);
}

/// The line a room left for the home page, if any. Reading it clears it.
pub fn take_notice() -> Option<String> {
    lightrooms::client::take_notice(APP)
}

/// What one server frame did.
#[derive(Debug)]
pub enum Got {
    /// A Welcome built a new replica.
    Welcome,
    /// The room or the server has no space, so this session is over.
    TurnedAway(TurnedAway),
    Frame,
}

#[derive(Debug)]
pub struct Session {
    pub room: String,
    pub name: String,
    pub hero: NewHero,
    replica: Option<Replica>,
    /// The place to take back on the next socket.
    seat: Option<Seat>,
    /// Whether this tab has been in the room before.
    returning: bool,
    /// When the room first said it was full.
    full_since: Option<f64>,
    link: Link,
    pub leaving: bool,
}

impl Session {
    pub fn new(room: String, name: String, hero: NewHero) -> Session {
        Session {
            seat: load_seat(&room, &name),
            returning: Resume::new(APP, &room).load().is_some(),
            full_since: None,
            room,
            name,
            hero,
            replica: None,
            link: Link::default(),
            leaving: false,
        }
    }

    pub fn replica(&self) -> Option<&Replica> {
        self.replica.as_ref()
    }

    pub fn replica_mut(&mut self) -> Option<&mut Replica> {
        self.replica.as_mut()
    }

    pub fn attach(&mut self, socket: Socket) {
        self.link.attach(socket);
        self.replica = None;
    }

    /// Says hello with this browser's hero and, for a host, its world.
    pub fn opened(&self) {
        if let Some(s) = self.link.socket() {
            let save = crate::store::hero(&self.name);
            let world = crate::store::world(&self.room);
            s.send(Replica::hello(&self.name, self.hero, save, world, self.seat.as_ref().map(Seat::id)).as_bytes());
        }
    }

    /// `Err` drops the socket, and the next one joins with what is left of
    /// the seat.
    pub fn receive(&mut self, bytes: &[u8], now_ms: f64) -> Result<Got, WireError> {
        let wall = js_sys::Date::now();
        match &mut self.replica {
            None => {
                if let Some(why) = turned_away(bytes) {
                    let since = *self.full_since.get_or_insert(wall);
                    if why == TurnedAway::RoomFull && self.returning && wall - since < FULL_RETRY_MS {
                        return Err(WireError::Unexpected);
                    }
                    self.leaving = true;
                    return Ok(Got::TurnedAway(why));
                }
                let r = Replica::new(bytes)?;
                self.full_since = None;
                self.returning = true;
                let seat = match self.seat.take().filter(|s| s.id() == r.you()) {
                    Some(s) if s.is_ours(r.tick(), wall) => s,
                    Some(_) => {
                        // Whoever sat here was told `Replaced` and is joining
                        // again, so nobody misses the hero this takes along.
                        if let Some(s) = self.link.socket() {
                            s.send(Replica::leave().as_bytes());
                        }
                        forget_seat(&self.room);
                        return Err(WireError::Unexpected);
                    }
                    None => Seat::new(r.you(), &self.name, r.tick(), wall),
                };
                save_seat(&self.room, &seat);
                self.seat = Some(seat);
                self.replica = Some(r);
                self.link.welcomed();
                Ok(Got::Welcome)
            }
            Some(r) => {
                r.receive(bytes, now_ms)?;
                if let Some(save) = r.take_save() {
                    crate::store::set_hero(&self.name, &save);
                }
                if let Some(w) = r.take_world() {
                    crate::store::set_world(&self.room, &w);
                }
                if r.replaced() {
                    self.seat = None;
                    forget_seat(&self.room);
                } else if let Some(s) = &mut self.seat
                    && s.hear(r.tick(), wall)
                {
                    save_seat(&self.room, s);
                }
                Ok(Got::Frame)
            }
        }
    }

    /// Tells the room this player is gone for good, and stops reconnecting.
    pub fn leave(&mut self) {
        self.send(&Replica::leave());
        self.leaving = true;
        self.seat = None;
        forget_seat(&self.room);
    }

    /// Sends once welcomed; earlier frames are dropped.
    pub fn send(&self, f: &Frame) {
        if let (Some(_), Some(s)) = (&self.replica, self.link.socket()) {
            s.send(f.as_bytes());
        }
    }

    /// The socket is gone. Returns how long to wait before the next try.
    pub fn closed(&mut self) -> u32 {
        self.replica = None;
        self.link.closed()
    }
}
