//! The home page's pure parts: which room the URL names, and what the room
//! list says and allows.

use game::rooms::{Listed, Listing, Stage};

pub use lightrooms::rooms::{random_room, room_from_hash};

/// Why Create would be refused for `name` right now.
pub fn create_blocked(listing: &Listing, name: &str) -> Option<String> {
    if listing.rooms.iter().any(|r| r.name == name) {
        Some(format!("#{name} already exists. Join it below."))
    } else if listing.full {
        Some(format!("The server is running its limit of {} rooms. Join one below.", listing.max))
    } else {
        None
    }
}

/// A room tile's chip: what the room is doing.
pub fn stage(r: &Listed) -> &'static str {
    match r.summary.stage {
        Stage::Lobby => "Lobby",
        Stage::Playing => "Playing",
        Stage::Results => "Between rounds",
    }
}

/// A room tile's head count.
pub fn players(r: &Listed) -> String {
    match r.summary.players {
        1 => "1 player".to_owned(),
        n => format!("{n} players"),
    }
}

/// The line under "Choose a room": how many rooms run against the cap.
pub fn availability(listing: &Listing) -> String {
    if listing.full {
        format!("Room limit of {} reached. Join one below.", listing.max)
    } else if listing.rooms.is_empty() {
        "No rooms yet. Create the first one!".into()
    } else {
        format!("{} of {} rooms in use", listing.rooms.len(), listing.max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game::rooms::{MAX_ROOMS, Summary};

    fn listed(name: &str, players: u8, host: Option<&str>, stage: Stage) -> Listed {
        Listed {
            name: name.into(),
            summary: Summary {
                players,
                host: host.map(Into::into),
                stage,
            },
        }
    }

    #[test]
    fn create_is_blocked_by_a_taken_name_or_a_full_server() {
        let one = Listing::new(vec![listed("a", 1, None, Stage::Lobby)]);
        assert!(create_blocked(&one, "b").is_none());
        assert!(create_blocked(&one, "a").is_some_and(|w| w.contains("#a")));
        let full = Listing::new((0..MAX_ROOMS).map(|i| listed(&format!("r{i}"), 1, None, Stage::Lobby)));
        assert!(create_blocked(&full, "new").is_some_and(|w| w.contains("20 rooms")));
    }

    #[test]
    fn the_list_reads_the_listing_json_the_servers_send() {
        let json = r#"{"max":20,"full":false,"rooms":[
            {"name":"a","players":2,"host":"Ann","stage":"Playing"},
            {"name":"b","players":1,"host":null,"stage":"Lobby"}]}"#;
        let listing: Listing = serde_json::from_str(json).unwrap();
        let tiles: Vec<(&str, String)> = listing.rooms.iter().map(|r| (stage(r), players(r))).collect();
        assert_eq!(tiles, [("Playing", "2 players".to_owned()), ("Lobby", "1 player".to_owned())]);
        assert_eq!(listing.rooms[0].summary.host.as_deref(), Some("Ann"));
        assert_eq!(availability(&listing), "2 of 20 rooms in use");
        assert_eq!(availability(&Listing::new(vec![])), "No rooms yet. Create the first one!");
    }
}
