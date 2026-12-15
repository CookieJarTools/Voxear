//! Steam's callbacks, read from the bytes Steam hands over. Each is a C
//! struct of Steamworks' headers, laid out as Steam builds them: packed to
//! 4 bytes on Linux and macOS, to 8 on Windows, which moves a 64-bit field
//! that follows a 32-bit one.

/// Each callback's number, from Steamworks' headers.
pub(crate) const GAME_LOBBY_JOIN_REQUESTED: i32 = 300 + 33;
pub(crate) const LOBBY_ENTER: i32 = 500 + 4;
pub(crate) const LOBBY_DATA_UPDATE: i32 = 500 + 5;
pub(crate) const LOBBY_CHAT_UPDATE: i32 = 500 + 6;
pub(crate) const LOBBY_CHAT_MSG: i32 = 500 + 7;
pub(crate) const LOBBY_MATCH_LIST: i32 = 500 + 10;
pub(crate) const LOBBY_KICKED: i32 = 500 + 12;
pub(crate) const LOBBY_CREATED: i32 = 500 + 13;
pub(crate) const CALL_COMPLETED: i32 = 700 + 3;
pub(crate) const SESSION_REQUEST: i32 = 1250 + 1;

/// `k_EResultOK`.
pub(crate) const RESULT_OK: i32 = 1;
/// `k_EChatRoomEnterResponseSuccess`.
pub(crate) const ENTERED: u32 = 1;
/// `k_EChatEntryTypeChatMsg`.
pub(crate) const CHAT_MESSAGE: i32 = 1;

/// `EChatMemberStateChange`'s bits.
pub(crate) const MEMBER_ENTERED: u32 = 0x1;
pub(crate) const MEMBER_GONE: u32 = 0x2 | 0x4 | 0x8 | 0x10;

/// `k_ESteamNetworkingIdentityType_SteamID`.
pub(crate) const IDENTITY_STEAM_ID: i32 = 16;
/// `sizeof(SteamNetworkingIdentity)`: packed to 1 byte, a type, a size and
/// 128 bytes for any kind of identity.
pub(crate) const IDENTITY_SIZE: usize = 136;

/// Where a 64-bit field following a 32-bit one starts.
#[cfg(windows)]
const AFTER_32: usize = 8;
#[cfg(not(windows))]
const AFTER_32: usize = 4;

/// A callback this provider listens for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Callback {
    /// `LobbyEnter_t`: this game is in a lobby, or was refused.
    LobbyEnter { lobby: u64, response: u32 },
    /// `LobbyDataUpdate_t`: the lobby's data or a member's changed.
    LobbyDataUpdate { lobby: u64, member: u64 },
    /// `LobbyChatUpdate_t`: someone came in or went.
    LobbyChatUpdate { lobby: u64, changed: u64, change: u32 },
    /// `LobbyChatMsg_t`: a line, read with `GetLobbyChatEntry`.
    LobbyChatMsg { lobby: u64, user: u64, chat: i32 },
    /// `LobbyMatchList_t`: how many a search found.
    LobbyMatchList { count: u32 },
    /// `LobbyKicked_t`: put out, as when Steam lost this game's connection.
    LobbyKicked { lobby: u64 },
    /// `LobbyCreated_t`.
    LobbyCreated { result: i32, lobby: u64 },
    /// `GameLobbyJoinRequested_t`: the player accepted an invitation, or
    /// chose to join a friend's lobby, while the game runs.
    GameLobbyJoinRequested { lobby: u64 },
    /// `SteamAPICallCompleted_t`: an asynchronous call's answer is ready.
    CallCompleted { call: u64, callback: i32, size: u32 },
    /// `SteamNetworkingMessagesSessionRequest_t`: someone not yet talked
    /// to sends messages, by their Steam ID.
    SessionRequest { from: u64 },
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn i32_at(bytes: &[u8], at: usize) -> Option<i32> {
    u32_at(bytes, at).map(|value| value as i32)
}

/// The callback numbered `id`, read from its struct's bytes; none for
/// others, or bytes too few.
pub(crate) fn parse(id: i32, bytes: &[u8]) -> Option<Callback> {
    Some(match id {
        LOBBY_ENTER => Callback::LobbyEnter { lobby: u64_at(bytes, 0)?, response: u32_at(bytes, 16)? },
        LOBBY_DATA_UPDATE => Callback::LobbyDataUpdate { lobby: u64_at(bytes, 0)?, member: u64_at(bytes, 8)? },
        LOBBY_CHAT_UPDATE => Callback::LobbyChatUpdate {
            lobby: u64_at(bytes, 0)?,
            changed: u64_at(bytes, 8)?,
            change: u32_at(bytes, 24)?,
        },
        LOBBY_CHAT_MSG => {
            Callback::LobbyChatMsg { lobby: u64_at(bytes, 0)?, user: u64_at(bytes, 8)?, chat: i32_at(bytes, 20)? }
        }
        LOBBY_MATCH_LIST => Callback::LobbyMatchList { count: u32_at(bytes, 0)? },
        LOBBY_KICKED => Callback::LobbyKicked { lobby: u64_at(bytes, 0)? },
        LOBBY_CREATED => Callback::LobbyCreated { result: i32_at(bytes, 0)?, lobby: u64_at(bytes, AFTER_32)? },
        GAME_LOBBY_JOIN_REQUESTED => Callback::GameLobbyJoinRequested { lobby: u64_at(bytes, 0)? },
        CALL_COMPLETED => {
            Callback::CallCompleted { call: u64_at(bytes, 0)?, callback: i32_at(bytes, 8)?, size: u32_at(bytes, 12)? }
        }
        SESSION_REQUEST => {
            // Only Steam IDs are answered; other kinds of identity are not this provider's.
            (i32_at(bytes, 0)? == IDENTITY_STEAM_ID).then_some(())?;
            Callback::SessionRequest { from: u64_at(bytes, 8)? }
        }
        _ => return None,
    })
}

/// A `SteamNetworkingIdentity` naming a Steam ID, as `SetSteamID64` makes.
pub(crate) fn identity(steam_id: u64) -> [u8; IDENTITY_SIZE] {
    let mut bytes = [0u8; IDENTITY_SIZE];
    bytes[0..4].copy_from_slice(&IDENTITY_STEAM_ID.to_le_bytes());
    bytes[4..8].copy_from_slice(&8i32.to_le_bytes());
    bytes[8..16].copy_from_slice(&steam_id.to_le_bytes());
    bytes
}

/// The Steam ID a `SteamNetworkingIdentity` names, if it names one.
pub(crate) fn identity_steam_id(bytes: &[u8]) -> Option<u64> {
    (i32_at(bytes, 0)? == IDENTITY_STEAM_ID).then(|| u64_at(bytes, 8)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes laid out as a C struct of `fields`, each at its offset.
    fn laid_out(size: usize, fields: &[(usize, &[u8])]) -> Vec<u8> {
        let mut bytes = vec![0xcd; size];
        for (at, field) in fields {
            bytes[*at..*at + field.len()].copy_from_slice(field);
        }
        bytes
    }

    const LOBBY: u64 = 0x0186_0000_1234_5678;
    const USER: u64 = 0x0110_0001_0000_0042;

    #[test]
    fn lobby_callbacks_read_their_fields() {
        let enter = laid_out(20, &[(0, &LOBBY.to_le_bytes()), (8, &[0; 4]), (12, &[0]), (16, &4u32.to_le_bytes())]);
        assert_eq!(parse(LOBBY_ENTER, &enter), Some(Callback::LobbyEnter { lobby: LOBBY, response: 4 }));

        let update = laid_out(20, &[(0, &LOBBY.to_le_bytes()), (8, &USER.to_le_bytes()), (16, &[1])]);
        assert_eq!(parse(LOBBY_DATA_UPDATE, &update), Some(Callback::LobbyDataUpdate { lobby: LOBBY, member: USER }));

        let chat_update = laid_out(
            28,
            &[
                (0, &LOBBY.to_le_bytes()),
                (8, &USER.to_le_bytes()),
                (16, &LOBBY.to_le_bytes()),
                (24, &2u32.to_le_bytes()),
            ],
        );
        assert_eq!(
            parse(LOBBY_CHAT_UPDATE, &chat_update),
            Some(Callback::LobbyChatUpdate { lobby: LOBBY, changed: USER, change: 2 })
        );

        let message =
            laid_out(24, &[(0, &LOBBY.to_le_bytes()), (8, &USER.to_le_bytes()), (16, &[1]), (20, &7i32.to_le_bytes())]);
        assert_eq!(parse(LOBBY_CHAT_MSG, &message), Some(Callback::LobbyChatMsg { lobby: LOBBY, user: USER, chat: 7 }));

        assert_eq!(parse(LOBBY_MATCH_LIST, &3u32.to_le_bytes()), Some(Callback::LobbyMatchList { count: 3 }));
        let invited = laid_out(16, &[(0, &LOBBY.to_le_bytes()), (8, &USER.to_le_bytes())]);
        assert_eq!(parse(GAME_LOBBY_JOIN_REQUESTED, &invited), Some(Callback::GameLobbyJoinRequested { lobby: LOBBY }));
    }

    #[test]
    fn a_made_lobby_is_read_where_this_system_packs_it() {
        let made = laid_out(AFTER_32 + 8, &[(0, &RESULT_OK.to_le_bytes()), (AFTER_32, &LOBBY.to_le_bytes())]);
        assert_eq!(parse(LOBBY_CREATED, &made), Some(Callback::LobbyCreated { result: RESULT_OK, lobby: LOBBY }));
        assert_eq!(parse(LOBBY_CREATED, &made[..AFTER_32 + 4]), None, "too few bytes");
    }

    #[test]
    fn finished_calls_and_session_requests_are_read() {
        let done =
            laid_out(16, &[(0, &99u64.to_le_bytes()), (8, &LOBBY_CREATED.to_le_bytes()), (12, &24u32.to_le_bytes())]);
        assert_eq!(
            parse(CALL_COMPLETED, &done),
            Some(Callback::CallCompleted { call: 99, callback: LOBBY_CREATED, size: 24 })
        );

        let asked = identity(USER);
        assert_eq!(parse(SESSION_REQUEST, &asked), Some(Callback::SessionRequest { from: USER }));
        assert_eq!(identity_steam_id(&asked), Some(USER));
        let mut by_address = asked;
        by_address[0..4].copy_from_slice(&1i32.to_le_bytes());
        assert_eq!(parse(SESSION_REQUEST, &by_address), None, "an IP address is not a Steam ID");
        assert_eq!(parse(12345, &asked), None, "callbacks not listened for are passed by");
    }
}
