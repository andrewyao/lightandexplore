//! The home page's pure parts: which room the URL names, what the room list
//! lets a player do, and how a room's name reads.

use game::MAX_PLAYERS;
use game::rooms::{Listing, MAX_ROOMS, TurnedAway};

use lightrooms::rooms::random_room;
pub use lightrooms::rooms::room_from_hash;

/// What the home page offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choices {
    /// The server has a room to spare for a new game.
    pub start: bool,
    /// The rooms a player can join now. Every room here is always playing,
    /// so only a full one is left out.
    pub open: Vec<String>,
}

impl Choices {
    pub fn new(listing: &Listing) -> Choices {
        Choices {
            start: !listing.full,
            open: listing
                .rooms
                .iter()
                .filter(|r| usize::from(r.summary.players) < MAX_PLAYERS)
                .map(|r| r.name.clone())
                .collect(),
        }
    }

    pub fn start_label(&self) -> &'static str {
        if self.open.is_empty() { "Start Game" } else { "Start new Game" }
    }

    pub fn busy(&self) -> bool {
        !self.start && self.open.is_empty()
    }
}

/// A name for a new room: `random`'s, or the next one after it that no
/// listed room has. A room's world is kept by its name, so names stay random
/// rather than counting up from 1.
pub fn new_room(listing: &Listing, random: u32) -> String {
    let mut n = random % 10_000;
    loop {
        let name = random_room(n);
        if listing.rooms.iter().all(|r| r.name != name) {
            return name;
        }
        n += 1;
    }
}

/// How a room's name reads. The digits stay as written: `room-0427` and
/// `room-427` are two rooms.
pub fn title(room: &str) -> String {
    match room.strip_prefix("room-") {
        Some(n) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => format!("Room {n}"),
        _ => format!("Room #{room}"),
    }
}

/// What the home page says to a player `room` turned away.
pub fn refusal(why: TurnedAway, room: &str) -> String {
    match why {
        TurnedAway::RoomFull => "That spot is no longer available. Choose another room or create one.".into(),
        TurnedAway::ServerFull => format!(
            "The server is running its limit of {MAX_ROOMS} rooms, so {} could not start. Join one below.",
            title(room)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game::rooms::{Listed, Stage, Summary};

    fn listed(name: &str, players: usize) -> Listed {
        Listed {
            name: name.into(),
            summary: Summary {
                players: players as u8,
                host: None,
                stage: Stage::Playing,
            },
        }
    }

    fn server_full(players: usize) -> Listing {
        Listing::new((0..MAX_ROOMS).map(|i| listed(&format!("r{i}"), players)))
    }

    #[test]
    fn with_no_room_to_join_home_offers_only_start_game() {
        for rooms in [vec![], vec![listed("room-0001", MAX_PLAYERS)]] {
            let c = Choices::new(&Listing::new(rooms));
            assert!(c.start && c.open.is_empty() && !c.busy());
            assert_eq!(c.start_label(), "Start Game");
        }
    }

    #[test]
    fn a_playing_room_can_be_joined_until_it_is_full() {
        let json = r#"{"max":20,"full":false,"rooms":[
            {"name":"room-7005","players":7,"host":"Ann","stage":"Playing"},
            {"name":"den","players":8,"host":"Ben","stage":"Playing"}]}"#;
        let c = Choices::new(&serde_json::from_str(json).unwrap());
        assert!(c.start);
        assert_eq!(c.start_label(), "Start new Game");
        assert_eq!(c.open, ["room-7005"]);
    }

    #[test]
    fn at_the_servers_limit_no_new_game_is_offered() {
        let joinable = Choices::new(&server_full(1));
        assert!(!joinable.start && !joinable.busy());
        assert_eq!(joinable.open.len(), MAX_ROOMS);
        assert!(Choices::new(&server_full(MAX_PLAYERS)).busy());
    }

    #[test]
    fn a_new_room_never_takes_a_listed_name() {
        let l = Listing::new([listed("room-9999", MAX_PLAYERS), listed("room-0000", 1)]);
        assert_eq!(new_room(&l, 9999), "room-0001");
        assert_eq!(new_room(&l, 427), "room-0427");
    }

    #[test]
    fn a_title_keeps_the_name_exactly_as_the_link_has_it() {
        assert_eq!(title("room-7005"), "Room 7005");
        assert_eq!(title("room-0427"), "Room 0427");
        assert_eq!(title("room-99999999999999999999999"), "Room 99999999999999999999999");
        for name in ["den", "room", "room-", "room-two", "room-1-2"] {
            assert_eq!(title(name), format!("Room #{name}"));
        }
    }

    #[test]
    fn a_refusal_says_why_and_what_to_do_next() {
        assert_eq!(
            refusal(TurnedAway::RoomFull, "room-7005"),
            "That spot is no longer available. Choose another room or create one."
        );
        assert_eq!(
            refusal(TurnedAway::ServerFull, "room-0427"),
            "The server is running its limit of 20 rooms, so Room 0427 could not start. Join one below."
        );
    }
}
