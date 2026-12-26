//! The room list types come from lightrooms; what is the game's own is
//! the frames that turn a socket away instead of welcoming it.

pub use lightrooms::rooms::{Listed, Listing, MAX_ROOMS, Stage, Summary};

use crate::wire::{self, Frame, ServerMsg};

/// The only frame a shell sends on a socket whose hello would start a room
/// past `MAX_ROOMS`, just before it closes.
pub fn full() -> Frame {
    wire::frame(&ServerMsg::Full)
}

/// Why a socket's first frame was not a welcome. Trying again would get the
/// same answer, so the player goes home instead.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TurnedAway {
    /// The server runs its limit of rooms and would not start this one.
    ServerFull,
    /// The room has all the players it takes.
    RoomFull,
}

/// Reads a socket's first frame as a refusal, if it is one.
pub fn turned_away(bytes: &[u8]) -> Option<TurnedAway> {
    match wire::decode::<ServerMsg>(bytes) {
        Ok(ServerMsg::Full) => Some(TurnedAway::ServerFull),
        Ok(ServerMsg::Refused(_)) => Some(TurnedAway::RoomFull),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_frames_that_refuse_a_join_turn_a_player_away() {
        assert_eq!(turned_away(full().as_bytes()), Some(TurnedAway::ServerFull));
        assert_eq!(turned_away(&wire::encode(&ServerMsg::Refused("full".into()))), Some(TurnedAway::RoomFull));
        assert_eq!(turned_away(&wire::encode(&ServerMsg::Replaced)), None);
        assert_eq!(turned_away(&[]), None);
    }
}
