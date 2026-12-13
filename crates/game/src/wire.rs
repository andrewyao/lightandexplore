//! The byte format. Everything here except `Frame` and `WireError` is private.
//!
//! `Room` and `Replica` take bytes and return `Frame`s, so neither shell
//! names a message and postcard stays changeable in this file.
//!
//! Layout: byte 0 is `VERSION`, the rest is postcard. Decode rejects another
//! version, trailing bytes, and non-finite floats (via `geom`'s leaf types).
//!
//! WIRE STABILITY: enum variants and struct fields are append-only.

use serde::{Deserialize, Serialize};

use crate::geom::Vec2;
use crate::item::{Base, ItemAt, Material, Potion, Slot};
use crate::model::{ActorId, ActorState, Event, FlightView, Input, LootView, Member, PartyView, Sheet, Tick, Vitals};
use crate::save::{CharacterSave, WorldSave};
use crate::stats::{Attr, Class};
use crate::world::{Chunk, ChunkKey};

pub(crate) const VERSION: u8 = 11;
/// The largest frame a client may send. Saves are the biggest.
pub const MAX_CLIENT_FRAME: usize = 64 * 1024;

/// One WebSocket binary message. Opaque to shells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame(pub(crate) Vec<u8>);

impl Frame {
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl AsRef<[u8]> for Frame {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WireError {
    Version {
        got: u8,
    },
    Malformed,
    /// A well-formed message that is not valid at this point in the protocol.
    Unexpected,
}

/// Who a brand-new hero is, when the browser has no save.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewHero {
    pub class: Class,
    pub female: bool,
}

/// What a merchant sells.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ware {
    Potion(Potion),
    Item(Base),
}

/// Something a player does once, apart from moving and fighting.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    /// Wear the backpack item at this index.
    Equip(u8),
    Unequip(Slot),
    /// Throw away the backpack item at this index.
    Discard(u8),
    /// Sell the backpack item at this index. In town.
    Sell(u8),
    /// Hand the backpack item at index `item` to the hero `to`, within
    /// `GIVE_REACH`.
    Give {
        item: u8,
        to: ActorId,
    },
    /// Buy from the merchant. In town.
    Buy(Ware),
    /// Spend a point on an attribute.
    Spend(Attr),
    /// Drink a potion. A revive draught goes to the nearest downed ally,
    /// else to yourself.
    Drink(Potion),
    /// Use a chest, ore, log, or shrine.
    Use {
        chunk: ChunkKey,
        prop: u16,
    },
    /// Ask a bot hero to join you.
    Recruit(ActorId),
    /// Send a companion home.
    Dismiss(ActorId),
    /// Ask to go to the player `to`: its party's leader lets you in, and
    /// you get there `way`. Within one party, you go without asking.
    Ask {
        to: ActorId,
        way: Way,
    },
    /// A leader lets a player in, or not.
    Decide {
        who: ActorId,
        accept: bool,
    },
    /// A leader sends a player out of the party.
    Kick(ActorId),
    /// Leave the party you are in.
    LeaveParty,
    /// Forge at a town's anvil. Mechanics only. `timing` is how close each
    /// strike of heat, hammer, and quench landed, 0 to 100.
    Forge {
        base: Base,
        material: Material,
        timing: [u8; 3],
    },
    /// While downed: give up and go back to town now.
    Respawn,
    /// Raise a weapon one plus at a town's anvil. Mechanics only.
    Enhance(ItemAt),
    /// Take back the last equip, unequip, discard, sale, purchase, spent
    /// point, or health or blood draught, if nothing has changed since.
    Undo,
    /// At a town's waystone: go to another town whose gate stands open.
    Travel(u16),
    /// In an open town: become another class, every earned attribute point
    /// back to spend.
    Retrain(Class),
    /// In an open town: take the errand of the road to the next town.
    Errand,
    /// Give up the errand under way.
    DropErrand,
}

/// How a player who asked gets to the one it asked for.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Way {
    /// On foot, the room steering, at `RUSH_STEPS` times its pace.
    Run,
    /// At once, behind them.
    Teleport,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum ClientMsg {
    /// First frame on every socket. `resume` is the id a reloaded client held.
    Hello {
        name: String,
        hero: NewHero,
        save: Option<CharacterSave>,
        world: Option<WorldSave>,
        resume: Option<ActorId>,
    },
    Input(Input),
    Act(Action),
    /// The player leaves the room for good.
    Leave,
    /// Several ticks of `Input`, oldest first.
    Inputs(Vec<Input>),
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum ServerMsg {
    /// First frame on every socket.
    Welcome {
        you: ActorId,
        host: Option<ActorId>,
        seed: u64,
        tick: Tick,
    },
    Roster {
        host: Option<ActorId>,
        members: Vec<Member>,
    },
    /// A chunk came into reach. `opened` lists its used-up props.
    Chunk {
        chunk: Box<Chunk>,
        opened: Vec<u16>,
    },
    /// A chunk went out of reach.
    Forget(ChunkKey),
    /// The towns whose guardians have fallen.
    Progress {
        slain: Vec<u16>,
    },
    /// Every tick. Filtered per recipient by distance. `ack` is the last
    /// `Input::tick` the room consumed for the recipient.
    Snapshot {
        tick: Tick,
        ack: Tick,
        actors: Vec<ActorState>,
        flights: Vec<FlightView>,
        loot: Vec<LootView>,
        events: Vec<Event>,
        /// The recipient's own pools, while it has a hero.
        vitals: Option<Vitals>,
    },
    Sheet(Box<Sheet>),
    Party(Option<PartyView>),
    /// A line for this player alone.
    Notice(String),
    Save(Box<CharacterSave>),
    World(WorldSave),
    /// A prop was used up.
    Opened {
        chunk: ChunkKey,
        prop: u16,
    },
    /// Sent instead of a welcome when the room is full of players. The
    /// socket closes after it.
    Refused(String),
    /// Sent to a socket whose player a newer socket resumed, just before it
    /// closes.
    Replaced,
    /// Sent instead of a welcome when the hello would start a room past
    /// `rooms::MAX_ROOMS`. The socket closes after it.
    Full,
    /// Where the road's towns are, for the map. Sent after the welcome.
    Towns(Vec<Vec2>),
}

pub(crate) fn encode<T: Serialize>(msg: &T) -> Vec<u8> {
    let mut out = vec![VERSION];
    out.extend(postcard::to_allocvec(msg).expect("in-memory encode cannot fail"));
    out
}

pub(crate) fn frame<T: Serialize>(msg: &T) -> Frame {
    Frame(encode(msg))
}

pub(crate) fn decode<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T, WireError> {
    let (&version, body) = bytes.split_first().ok_or(WireError::Malformed)?;
    if version != VERSION {
        return Err(WireError::Version { got: version });
    }
    match postcard::take_from_bytes(body) {
        Ok((msg, [])) => Ok(msg),
        _ => Err(WireError::Malformed),
    }
}

pub(crate) fn decode_client(bytes: &[u8]) -> Result<ClientMsg, WireError> {
    if bytes.len() > MAX_CLIENT_FRAME {
        return Err(WireError::Malformed);
    }
    decode(bytes)
}

/// A message from the room, with any chunk in it held to
/// `Chunk::within_limits`.
pub(crate) fn decode_server(bytes: &[u8]) -> Result<ServerMsg, WireError> {
    let msg: ServerMsg = decode(bytes)?;
    match &msg {
        ServerMsg::Chunk { chunk, .. } if !chunk.within_limits() => Err(WireError::Malformed),
        ServerMsg::Towns(t) if t.len() > crate::world::MAX_TOWNS => Err(WireError::Malformed),
        _ => Ok(msg),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{Map, generate};

    #[test]
    fn a_generated_chunk_round_trips() {
        let map = Map::new(3);
        let chunk = generate(3, ChunkKey::new(0, 0), &map.route);
        let bytes = encode(&ServerMsg::Chunk {
            chunk: Box::new(chunk.clone()),
            opened: vec![1],
        });
        match decode_server(&bytes) {
            Ok(ServerMsg::Chunk { chunk: got, .. }) => {
                assert_eq!(
                    *got,
                    Chunk {
                        spawns: Vec::new(),
                        ..chunk.clone()
                    }
                );
                assert!(got.spawns.is_empty(), "spawns stay on the server");
            }
            other => panic!("{other:?}"),
        }
        let mut bad = chunk;
        bad.heights[7] = f32::NAN;
        let bytes = encode(&ServerMsg::Chunk {
            chunk: Box::new(bad),
            opened: Vec::new(),
        });
        assert_eq!(decode_server(&bytes).err(), Some(WireError::Malformed));
    }

    #[test]
    fn every_kind_of_loot_round_trips() {
        use crate::item::Grade;
        use crate::model::LootKind;
        let kinds = [LootKind::Gold]
            .into_iter()
            .chain(Potion::ALL.map(LootKind::Potion))
            .chain(Material::ALL.map(LootKind::Material))
            .chain(Base::ALL.into_iter().flat_map(|b| Grade::ALL.map(|g| LootKind::Item(b, g))));
        let loot: Vec<LootView> = kinds
            .enumerate()
            .map(|(i, kind)| LootView {
                id: i as u32,
                pos: Vec2::new(i as f32, -1.5),
                kind,
            })
            .collect();
        assert_eq!(decode::<Vec<LootView>>(&encode(&loot)), Ok(loot));
    }

    #[test]
    fn a_bundle_of_inputs_round_trips() {
        let ticks = [
            Input::default(),
            Input {
                tick: Tick(2),
                jump: true,
                ..Input::default()
            },
        ];
        match decode_client(&encode(&ClientMsg::Inputs(ticks.to_vec()))) {
            Ok(ClientMsg::Inputs(got)) => assert_eq!(got, ticks),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn decode_rejects_trailing_bytes_wrong_version_non_finite_and_oversized() {
        let input = ClientMsg::Input(Input::default());
        let mut bytes = encode(&input);
        assert!(decode_client(&bytes).is_ok());
        bytes.push(0);
        assert_eq!(decode_client(&bytes).err(), Some(WireError::Malformed));
        let mut wrong = encode(&input);
        wrong[0] = 99;
        assert_eq!(decode_client(&wrong).err(), Some(WireError::Version { got: 99 }));
        assert_eq!(decode_client(&[]).err(), Some(WireError::Malformed));
        let nan = encode(&ClientMsg::Input(Input {
            yaw: f32::NAN,
            ..Input::default()
        }));
        assert_eq!(decode_client(&nan).err(), Some(WireError::Malformed));
        let big = vec![VERSION; MAX_CLIENT_FRAME + 1];
        assert_eq!(decode_client(&big).err(), Some(WireError::Malformed));
    }
}
