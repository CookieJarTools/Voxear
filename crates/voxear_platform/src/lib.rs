//! Platform services: what a game asks of the place it is played through.
//! The first is **lobbies**, where players gather before a game and find
//! each other's games: made, found, joined and left through [`Lobbies`].
//!
//! - [`LocalLobbies`] needs no store: lobbies on the local network, found
//!   by asking on a multicast group ([`MulticastDiscovery`]), each held by
//!   its owner's game and joined over Voxear's own encrypted connections.
//!   [`MemoryDiscovery`] does the same in one process, for tests.
//! - [`SteamLobbies`] are Steam's, through the developer's own Steamworks
//!   library, with the game's packets through Steam's relay
//!   ([`SteamTransport`]).
//!
//! A lobby only gathers players. When its owner starts the game, the engine
//! hosts it and the members join it as any client joins a server (see
//! `voxear_engine::lobby`).
//!
//! Nothing here keeps a clock: [`Lobbies::update`] is given the time, in
//! seconds, as `voxear_net` is.

mod discovery;
mod local;
pub mod steam;
mod wire;

use std::collections::BTreeMap;
use std::net::SocketAddr;

pub use discovery::{
    DISCOVERY_GROUP, DISCOVERY_PORT, Discovery, MemoryDiscovery, MemoryDiscoveryBoard, MulticastDiscovery,
};
pub use local::LocalLobbies;
pub use steam::{SteamLobbies, SteamTransport};

/// A lobby, by the number its provider gave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct LobbyId(pub u64);

/// Someone in a lobby: a store's account, or on the local network a number
/// each game picks for itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct MemberId(pub u64);

/// The letters a lobby's code is written in: no I, L, O or U, which read as
/// other letters and numbers.
const CODE_LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

impl LobbyId {
    /// The lobby as a short code to read out or type, such as `K7P2QX9M`.
    pub fn code(self) -> String {
        let mut letters = Vec::new();
        let mut rest = self.0;
        loop {
            letters.push(CODE_LETTERS[(rest % 32) as usize]);
            rest /= 32;
            if rest == 0 {
                break;
            }
        }
        letters.reverse();
        String::from_utf8(letters).expect("code letters are ASCII")
    }

    /// The lobby a code names, read as [`LobbyId::code`] writes it, with
    /// small letters, spaces and dashes allowed, and I, L and O read as
    /// 1, 1 and 0.
    pub fn from_code(code: &str) -> Option<Self> {
        let mut number: u64 = 0;
        let mut any = false;
        for letter in code.chars().filter(|c| !matches!(c, ' ' | '-')) {
            let letter = match letter.to_ascii_uppercase() {
                'I' | 'L' => '1',
                'O' => '0',
                other => other,
            };
            let value = CODE_LETTERS.iter().position(|c| *c as char == letter)? as u64;
            number = number.checked_mul(32)?.checked_add(value)?;
            any = true;
        }
        any.then_some(Self(number))
    }
}

/// Who may find and join a lobby.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LobbyKind {
    /// Found by anyone looking.
    Public,
    /// Found by the owner's friends; on the local network, by anyone.
    #[default]
    FriendsOnly,
    /// Joined only by invitation or its code.
    Private,
}

/// What a lobby is made with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LobbyOptions {
    pub kind: LobbyKind,
    /// The most people in it, the owner among them.
    pub max_members: u16,
    /// Its data from the start, as [`Lobbies::set_data`] sets it.
    pub data: BTreeMap<String, String>,
}

impl Default for LobbyOptions {
    fn default() -> Self {
        Self { kind: LobbyKind::default(), max_members: 4, data: BTreeMap::new() }
    }
}

/// Someone in a lobby, as everyone in it sees them.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Member {
    pub id: MemberId,
    pub name: String,
    /// What they said of themselves: a character, ready or not.
    pub data: BTreeMap<String, String>,
}

/// The lobby this game is in, as everyone in it sees it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct LobbyView {
    pub id: LobbyId,
    pub kind: LobbyKind,
    pub owner: MemberId,
    pub max_members: u16,
    /// Whether more may join.
    pub joinable: bool,
    /// What the owner said of the lobby: the mode, the level.
    pub data: BTreeMap<String, String>,
    /// Everyone in it, the owner first.
    pub members: Vec<Member>,
}

impl LobbyView {
    pub fn member(&self, id: MemberId) -> Option<&Member> {
        self.members.iter().find(|member| member.id == id)
    }
}

/// A lobby as a search finds it, before joining.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct LobbyInfo {
    pub id: LobbyId,
    pub owner_name: String,
    pub members: u16,
    pub max_members: u16,
    pub data: BTreeMap<String, String>,
}

impl LobbyInfo {
    pub fn free(&self) -> u16 {
        self.max_members.saturating_sub(self.members)
    }
}

/// A test of a lobby's data in a search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Filter {
    Equals(String, String),
    NotEquals(String, String),
    /// The value, read as a whole number, is below this.
    Below(String, i64),
    /// The value, read as a whole number, is above this.
    Above(String, i64),
}

/// How far away lobbies may be, for stores that know.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Distance {
    Near,
    #[default]
    Default,
    Far,
    Worldwide,
}

/// What a search looks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LobbyQuery {
    pub filters: Vec<Filter>,
    /// The fewest free places a lobby must have.
    pub free: u16,
    pub distance: Distance,
    /// The most lobbies found.
    pub most: usize,
}

impl Default for LobbyQuery {
    fn default() -> Self {
        Self { filters: Vec::new(), free: 1, distance: Distance::Default, most: 50 }
    }
}

impl LobbyQuery {
    /// Whether a lobby found passes the filters and has room.
    pub fn matches(&self, lobby: &LobbyInfo) -> bool {
        let number = |key: &str| lobby.data.get(key).and_then(|v| v.trim().parse::<i64>().ok());
        lobby.free() >= self.free
            && self.filters.iter().all(|filter| match filter {
                Filter::Equals(key, value) => lobby.data.get(key) == Some(value),
                Filter::NotEquals(key, value) => lobby.data.get(key) != Some(value),
                Filter::Below(key, limit) => number(key).is_some_and(|n| n < *limit),
                Filter::Above(key, limit) => number(key).is_some_and(|n| n > *limit),
            })
    }
}

/// Why joining a lobby failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum JoinFailure {
    /// Nothing answered for it: gone, or out of reach.
    NotFound,
    Full,
    /// Its owner let no more in.
    Closed,
    /// It was made by another game, or another version of this one.
    OtherGame,
}

/// Why this game is no longer in its lobby.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum LeftReason {
    /// This game left.
    Left,
    /// The owner put this game out.
    Kicked,
    /// The owner left, which on the local network ends the lobby.
    Closed,
    /// Nothing more came from the owner.
    Lost,
}

/// What happened, for the game to hear of in order.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub enum LobbyEvent {
    /// A lobby this game asked for was made; it owns it.
    Created(LobbyId),
    /// This game is in a lobby it asked to join.
    Joined(LobbyId),
    JoinFailed(JoinFailure),
    /// What a search found, best first.
    Found(Vec<LobbyInfo>),
    /// Anything about the lobby changed: its data, a member's, who is in it.
    Changed,
    MemberJoined(MemberId),
    MemberLeft(MemberId),
    /// A line of chat, to everyone in the lobby.
    Message {
        from: MemberId,
        text: String,
    },
    Left(LeftReason),
}

/// Why a call was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LobbyError {
    NotInLobby,
    /// Only the lobby's owner may.
    NotOwner,
    /// Already in a lobby, or making or joining one.
    Busy,
    /// A key, value or line longer than lobbies take.
    TooLong,
    /// The provider could not open what it needs.
    Unavailable,
}

impl std::fmt::Display for LobbyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotInLobby => "not in a lobby",
            Self::NotOwner => "only the lobby's owner may",
            Self::Busy => "already in a lobby, or making or joining one",
            Self::TooLong => "longer than lobbies take",
            Self::Unavailable => "lobbies are not available",
        })
    }
}

impl std::error::Error for LobbyError {}

/// The longest key in a lobby's or member's data, in bytes.
pub const MAX_KEY: usize = 32;
/// The longest value, in bytes.
pub const MAX_VALUE: usize = 128;
/// The most bytes of keys and values a lobby holds, so that a search's
/// answer fits one packet.
pub const MAX_LOBBY_DATA: usize = 640;
/// The most bytes of keys and values each member holds.
pub const MAX_MEMBER_DATA: usize = 256;
/// The longest line of chat, in bytes.
pub const MAX_MESSAGE: usize = 256;
/// The longest name, in bytes; longer ones are cut.
pub const MAX_NAME: usize = 64;

/// Whose lobbies they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Provider {
    /// The local network's, with no store.
    Local,
    Steam,
}

/// Lobbies, as a provider keeps them. A game is in one lobby at a time.
pub trait Lobbies: Send + Sync {
    fn provider(&self) -> Provider;
    /// This game's player.
    fn me(&self) -> MemberId;
    fn my_name(&self) -> &str;
    /// Changes this game's player's name, where the provider lets the game
    /// name them and not while in a lobby; false where it may not.
    fn set_my_name(&mut self, name: &str) -> bool;
    /// Takes in what came and sends what is waiting: once a frame.
    fn update(&mut self, now: f64);
    /// Makes a lobby this game owns; [`LobbyEvent::Created`] says when.
    fn create(&mut self, options: LobbyOptions) -> Result<(), LobbyError>;
    /// Looks for lobbies of this game; [`LobbyEvent::Found`] says what.
    fn find(&mut self, query: LobbyQuery);
    /// Joins a lobby found, or named by its code; [`LobbyEvent::Joined`]
    /// or [`LobbyEvent::JoinFailed`] says how it went.
    fn join(&mut self, lobby: LobbyId) -> Result<(), LobbyError>;
    /// Leaves the lobby, or stops making or joining one.
    fn leave(&mut self);
    /// The lobby this game is in.
    fn lobby(&self) -> Option<&LobbyView>;
    /// Whether it is making or joining a lobby.
    fn is_busy(&self) -> bool;
    /// Sets the lobby's data (the owner's alone); an empty value removes it.
    fn set_data(&mut self, key: &str, value: &str) -> Result<(), LobbyError>;
    /// Sets this game's member's data; an empty value removes it.
    fn set_member_data(&mut self, key: &str, value: &str) -> Result<(), LobbyError>;
    /// Lets more in, or no more (the owner's alone).
    fn set_joinable(&mut self, joinable: bool) -> Result<(), LobbyError>;
    /// Sends a line of chat to everyone in the lobby.
    fn send_message(&mut self, text: &str) -> Result<(), LobbyError>;
    /// Puts a member out (the owner's alone).
    fn kick(&mut self, member: MemberId) -> Result<(), LobbyError>;
    /// The next thing that happened.
    fn take_event(&mut self) -> Option<LobbyEvent>;
    /// Where the owner's game is served on `port`, for a member to join it.
    fn game_address(&self, port: u16) -> Option<SocketAddr>;
    /// Opens the platform's own way to invite friends to the lobby, as
    /// Steam's overlay; refused where there is none.
    fn invite(&mut self) -> Result<(), LobbyError> {
        Err(LobbyError::Unavailable)
    }
    /// What the lobby's game is played over, where the provider has its
    /// own way, as Steam's relay; none plays it over UDP.
    fn transport(&self) -> Option<Box<dyn voxear_net::Transport>> {
        None
    }
}

/// Checks a key and value against the limits, and that a lobby's data with
/// them would fit in `room` bytes.
pub(crate) fn check_entry(
    data: &BTreeMap<String, String>,
    key: &str,
    value: &str,
    room: usize,
) -> Result<(), LobbyError> {
    if key.is_empty() || key.len() > MAX_KEY || value.len() > MAX_VALUE {
        return Err(LobbyError::TooLong);
    }
    let others: usize = data.iter().filter(|(k, _)| k.as_str() != key).map(|(k, v)| k.len() + v.len()).sum();
    let this = if value.is_empty() { 0 } else { key.len() + value.len() };
    if others + this > room {
        return Err(LobbyError::TooLong);
    }
    Ok(())
}

/// Sets or, with an empty value, removes a key.
pub(crate) fn apply_entry(data: &mut BTreeMap<String, String>, key: &str, value: &str) {
    if value.is_empty() {
        data.remove(key);
    } else {
        data.insert(key.to_string(), value.to_string());
    }
}

/// A name cut to [`MAX_NAME`] bytes at a character's edge.
pub(crate) fn cut_name(name: &str) -> String {
    let mut end = name.len().min(MAX_NAME);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name[..end].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_read_back_as_the_lobby_they_name() {
        for id in [0u64, 1, 31, 32, 0xff_ffff_ffff, u64::MAX] {
            assert_eq!(LobbyId::from_code(&LobbyId(id).code()), Some(LobbyId(id)));
        }
        let code = LobbyId(0x12_3456_789a).code();
        assert_eq!(code.len(), 8);
        let typed = format!("{}-{}", &code[..4].to_lowercase(), &code[4..]);
        assert_eq!(LobbyId::from_code(&typed), Some(LobbyId(0x12_3456_789a)));
        assert_eq!(LobbyId::from_code("OIL"), LobbyId::from_code("011"));
        assert_eq!(LobbyId::from_code("U"), None);
        assert_eq!(LobbyId::from_code(""), None);
    }

    #[test]
    fn queries_test_data_and_room() {
        let lobby = LobbyInfo {
            id: LobbyId(1),
            owner_name: "Ada".into(),
            members: 3,
            max_members: 4,
            data: [("mode".to_string(), "coop".to_string()), ("level".to_string(), "7".to_string())].into(),
        };
        let mut query = LobbyQuery::default();
        assert!(query.matches(&lobby));
        query.free = 2;
        assert!(!query.matches(&lobby), "one place left");
        query.free = 1;
        query.filters = vec![Filter::Equals("mode".into(), "coop".into()), Filter::Above("level".into(), 5)];
        assert!(query.matches(&lobby));
        query.filters.push(Filter::Below("level".into(), 7));
        assert!(!query.matches(&lobby));
        query.filters = vec![Filter::NotEquals("mode".into(), "coop".into())];
        assert!(!query.matches(&lobby));
    }

    #[test]
    fn data_is_kept_within_its_room() {
        let mut data = BTreeMap::new();
        assert_eq!(check_entry(&data, "", "x", 100), Err(LobbyError::TooLong));
        assert_eq!(check_entry(&data, &"k".repeat(MAX_KEY + 1), "x", 100), Err(LobbyError::TooLong));
        assert!(check_entry(&data, "a", &"x".repeat(60), 100).is_ok());
        apply_entry(&mut data, "a", &"x".repeat(60));
        assert_eq!(check_entry(&data, "b", &"x".repeat(60), 100), Err(LobbyError::TooLong));
        assert!(check_entry(&data, "a", &"y".repeat(90), 100).is_ok(), "a key's own old value makes room");
        apply_entry(&mut data, "a", "");
        assert!(data.is_empty());
        assert_eq!(cut_name(&"é".repeat(40)).len(), 64);
    }
}
