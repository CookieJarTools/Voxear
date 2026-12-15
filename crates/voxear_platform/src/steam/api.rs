//! Steam's flat C API, from the developer's own Steamworks library loaded
//! as the game starts. Voxear ships no Steamworks, which each developer
//! has from Valve under their own agreement: a game on Steam puts the SDK's
//! redistributable library beside its executable (`steam_api64.dll` on
//! Windows, `libsteam_api.so` on Linux, `libsteam_api.dylib` on macOS, from
//! the SDK's `redistributable_bin`), or names it with `VOXEAR_STEAMWORKS`.
//!
//! Steam is started once for the game's life, with its callbacks taken by
//! hand (`SteamAPI_ManualDispatch_*`), so nothing of Steam's runs but when
//! [`Steam::pump`] asks.

use std::ffi::{CStr, CString, c_char, c_void};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use super::callbacks::{self, CALL_COMPLETED, Callback, IDENTITY_SIZE};

/// The redistributable's name on this system.
#[cfg(windows)]
const LIBRARY: &str = "steam_api64.dll";
#[cfg(target_os = "macos")]
const LIBRARY: &str = "libsteam_api.dylib";
#[cfg(all(unix, not(target_os = "macos")))]
const LIBRARY: &str = "libsteam_api.so";

type Ptr = *mut c_void;

/// `CallbackMsg_t`.
#[repr(C)]
pub(crate) struct CallbackMsg {
    user: i32,
    callback: i32,
    param: *mut u8,
    size: i32,
}

/// The start of `SteamNetworkingMessage_t`, as far as is read.
#[repr(C)]
pub(crate) struct NetMessage {
    pub data: *mut c_void,
    pub size: i32,
    pub connection: u32,
    pub peer: [u8; IDENTITY_SIZE],
}

/// Declares the flat API's functions this provider calls, each loaded by
/// its name.
macro_rules! flat {
    ($($field:ident: fn($($arg:ty),*) $(-> $ret:ty)? = $symbol:literal;)*) => {
        pub(crate) struct Fns {
            $(pub $field: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
        }

        impl Fns {
            /// Every function, or the name of the first the library lacks.
            unsafe fn load(library: &libloading::Library) -> Result<Self, &'static str> {
                Ok(Self {
                    $($field: unsafe {
                        *library
                            .get::<unsafe extern "C" fn($($arg),*) $(-> $ret)?>(concat!($symbol, "\0").as_bytes())
                            .map_err(|_| $symbol)?
                    },)*
                })
            }
        }
    };
}

flat! {
    manual_dispatch: fn() = "SteamAPI_ManualDispatch_Init";
    pipe: fn() -> i32 = "SteamAPI_GetHSteamPipe";
    run_frame: fn(i32) = "SteamAPI_ManualDispatch_RunFrame";
    next_callback: fn(i32, *mut CallbackMsg) -> bool = "SteamAPI_ManualDispatch_GetNextCallback";
    free_callback: fn(i32) = "SteamAPI_ManualDispatch_FreeLastCallback";
    call_result: fn(i32, u64, *mut c_void, i32, i32, *mut bool) -> bool = "SteamAPI_ManualDispatch_GetAPICallResult";

    user: fn() -> Ptr = "SteamAPI_SteamUser_v023";
    friends: fn() -> Ptr = "SteamAPI_SteamFriends_v018";
    matchmaking: fn() -> Ptr = "SteamAPI_SteamMatchmaking_v009";
    messages: fn() -> Ptr = "SteamAPI_SteamNetworkingMessages_SteamAPI_v002";
    net_utils: fn() -> Ptr = "SteamAPI_SteamNetworkingUtils_SteamAPI_v004";

    steam_id: fn(Ptr) -> u64 = "SteamAPI_ISteamUser_GetSteamID";
    persona_name: fn(Ptr) -> *const c_char = "SteamAPI_ISteamFriends_GetPersonaName";
    friend_name: fn(Ptr, u64) -> *const c_char = "SteamAPI_ISteamFriends_GetFriendPersonaName";
    invite_dialog: fn(Ptr, u64) = "SteamAPI_ISteamFriends_ActivateGameOverlayInviteDialog";

    request_list: fn(Ptr) -> u64 = "SteamAPI_ISteamMatchmaking_RequestLobbyList";
    text_filter: fn(Ptr, *const c_char, *const c_char, i32) = "SteamAPI_ISteamMatchmaking_AddRequestLobbyListStringFilter";
    number_filter: fn(Ptr, *const c_char, i32, i32) = "SteamAPI_ISteamMatchmaking_AddRequestLobbyListNumericalFilter";
    slots_filter: fn(Ptr, i32) = "SteamAPI_ISteamMatchmaking_AddRequestLobbyListFilterSlotsAvailable";
    distance_filter: fn(Ptr, i32) = "SteamAPI_ISteamMatchmaking_AddRequestLobbyListDistanceFilter";
    count_filter: fn(Ptr, i32) = "SteamAPI_ISteamMatchmaking_AddRequestLobbyListResultCountFilter";
    lobby_by_index: fn(Ptr, i32) -> u64 = "SteamAPI_ISteamMatchmaking_GetLobbyByIndex";
    create_lobby: fn(Ptr, i32, i32) -> u64 = "SteamAPI_ISteamMatchmaking_CreateLobby";
    join_lobby: fn(Ptr, u64) -> u64 = "SteamAPI_ISteamMatchmaking_JoinLobby";
    leave_lobby: fn(Ptr, u64) = "SteamAPI_ISteamMatchmaking_LeaveLobby";
    member_count: fn(Ptr, u64) -> i32 = "SteamAPI_ISteamMatchmaking_GetNumLobbyMembers";
    member_by_index: fn(Ptr, u64, i32) -> u64 = "SteamAPI_ISteamMatchmaking_GetLobbyMemberByIndex";
    set_lobby_data: fn(Ptr, u64, *const c_char, *const c_char) -> bool = "SteamAPI_ISteamMatchmaking_SetLobbyData";
    data_count: fn(Ptr, u64) -> i32 = "SteamAPI_ISteamMatchmaking_GetLobbyDataCount";
    data_by_index: fn(Ptr, u64, i32, *mut c_char, i32, *mut c_char, i32) -> bool = "SteamAPI_ISteamMatchmaking_GetLobbyDataByIndex";
    delete_lobby_data: fn(Ptr, u64, *const c_char) -> bool = "SteamAPI_ISteamMatchmaking_DeleteLobbyData";
    member_data: fn(Ptr, u64, u64, *const c_char) -> *const c_char = "SteamAPI_ISteamMatchmaking_GetLobbyMemberData";
    set_member_data: fn(Ptr, u64, *const c_char, *const c_char) = "SteamAPI_ISteamMatchmaking_SetLobbyMemberData";
    send_chat: fn(Ptr, u64, *const c_void, i32) -> bool = "SteamAPI_ISteamMatchmaking_SendLobbyChatMsg";
    chat_entry: fn(Ptr, u64, i32, *mut u64, *mut c_void, i32, *mut i32) -> i32 = "SteamAPI_ISteamMatchmaking_GetLobbyChatEntry";
    member_limit: fn(Ptr, u64) -> i32 = "SteamAPI_ISteamMatchmaking_GetLobbyMemberLimit";
    set_joinable: fn(Ptr, u64, bool) -> bool = "SteamAPI_ISteamMatchmaking_SetLobbyJoinable";
    lobby_owner: fn(Ptr, u64) -> u64 = "SteamAPI_ISteamMatchmaking_GetLobbyOwner";

    send_message: fn(Ptr, *const u8, *const c_void, u32, i32, i32) -> i32 = "SteamAPI_ISteamNetworkingMessages_SendMessageToUser";
    receive_messages: fn(Ptr, i32, *mut *mut NetMessage, i32) -> i32 = "SteamAPI_ISteamNetworkingMessages_ReceiveMessagesOnChannel";
    accept_session: fn(Ptr, *const u8) -> bool = "SteamAPI_ISteamNetworkingMessages_AcceptSessionWithUser";
    release_message: fn(*mut NetMessage) = "SteamAPI_SteamNetworkingMessage_t_Release";
    init_relay: fn(Ptr) = "SteamAPI_ISteamNetworkingUtils_InitRelayNetworkAccess";
}

/// Steam, started for this game.
pub struct Steam {
    pub(crate) fns: Fns,
    pub(crate) user: Ptr,
    pub(crate) friends: Ptr,
    pub(crate) matchmaking: Ptr,
    pub(crate) messages: Ptr,
    pub(crate) net_utils: Ptr,
    /// `ISteamApps`, of whichever version the library has.
    apps: Ptr,
    language: Option<unsafe extern "C" fn(Ptr) -> *const c_char>,
    pipe: i32,
    /// One taker of callbacks at a time.
    pumping: Mutex<()>,
    _library: libloading::Library,
}

// SAFETY: Steam's interfaces are made to be called from any thread; taking callbacks is kept to one at a time.
unsafe impl Send for Steam {}
unsafe impl Sync for Steam {}

/// What [`Steam::pump`] took.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Dispatched {
    Callback(Callback),
    /// An asynchronous call's answer: none where it failed.
    Answer {
        call: u64,
        answer: Option<Callback>,
    },
}

static STEAM: OnceLock<Option<Steam>> = OnceLock::new();

/// Steam for this game: started the first time it is asked for, and none
/// without the developer's Steamworks library or without Steam running.
///
/// `app_id`, where given and the game was not started by Steam, is written
/// to `steam_appid.txt` in the working folder first, as Steam reads it
/// there for a game run from anywhere but Steam: development runs give it,
/// a released game's do not.
pub fn open(app_id: Option<u32>) -> Option<&'static Steam> {
    STEAM.get_or_init(|| start(app_id)).as_ref()
}

/// Steam, if it was started.
pub fn get() -> Option<&'static Steam> {
    STEAM.get().and_then(Option::as_ref)
}

/// Where the developer's Steamworks library is: named by
/// `VOXEAR_STEAMWORKS`, or beside the game's executable.
pub fn library_path() -> Option<PathBuf> {
    let named = std::env::var_os("VOXEAR_STEAMWORKS").map(PathBuf::from);
    let beside = || std::env::current_exe().ok()?.parent().map(|folder| folder.join(LIBRARY));
    named.or_else(beside).filter(|path| path.is_file())
}

/// Writes `steam_appid.txt` for a development run, unless Steam started
/// the game (it says so in `SteamAppId`) or the file says so already.
fn write_app_id(app_id: u32) {
    if std::env::var_os("SteamAppId").is_some() {
        return;
    }
    let path = PathBuf::from("steam_appid.txt");
    let wanted = app_id.to_string();
    if std::fs::read_to_string(&path).is_ok_and(|text| text.trim() == wanted) {
        return;
    }
    match std::fs::write(&path, &wanted) {
        Ok(()) => tracing::info!("wrote steam_appid.txt ({wanted}) in the working folder for Steam"),
        Err(error) => tracing::warn!("writing steam_appid.txt for Steam: {error}"),
    }
}

fn start(app_id: Option<u32>) -> Option<Steam> {
    let path = library_path()?;
    if let Some(app_id) = app_id {
        write_app_id(app_id);
    }
    // SAFETY: the library is Steam's own redistributable, which the developer put beside the game; its flat API is C,
    // and each function is given what Steamworks' steam_api_flat.h says it takes.
    unsafe {
        let library = match libloading::Library::new(&path) {
            Ok(library) => library,
            Err(error) => {
                tracing::warn!("{}: can't be loaded: {error}", path.display());
                return None;
            }
        };
        if !initialised(&library, &path) {
            return None;
        }
        let fns = match Fns::load(&library) {
            Ok(fns) => fns,
            Err(missing) => {
                tracing::warn!("{}: has no {missing}; Steamworks 1.59 or later is needed for lobbies", path.display());
                return None;
            }
        };
        (fns.manual_dispatch)();
        let apps = ["SteamAPI_SteamApps_v009\0", "SteamAPI_SteamApps_v008\0"]
            .iter()
            .find_map(|name| library.get::<unsafe extern "C" fn() -> Ptr>(name.as_bytes()).ok().map(|apps| apps()))
            .unwrap_or(std::ptr::null_mut());
        let language = library
            .get::<unsafe extern "C" fn(Ptr) -> *const c_char>(b"SteamAPI_ISteamApps_GetCurrentGameLanguage\0")
            .ok()
            .map(|language| *language);
        let steam = Steam {
            user: (fns.user)(),
            friends: (fns.friends)(),
            matchmaking: (fns.matchmaking)(),
            messages: (fns.messages)(),
            net_utils: (fns.net_utils)(),
            apps,
            language,
            pipe: (fns.pipe)(),
            pumping: Mutex::new(()),
            fns,
            _library: library,
        };
        if [steam.user, steam.friends, steam.matchmaking, steam.messages].iter().any(|it| it.is_null()) {
            tracing::warn!("{}: Steam started, but without its matchmaking or networking", path.display());
            return None;
        }
        tracing::info!("Steam is running for this game, as {}", steam.my_name());
        Some(steam)
    }
}

/// Starts Steam's API: `SteamAPI_InitFlat` from Steamworks 1.59 on, or
/// `SteamAPI_Init` before.
unsafe fn initialised(library: &libloading::Library, path: &std::path::Path) -> bool {
    unsafe {
        if let Ok(init) = library.get::<unsafe extern "C" fn(*mut [c_char; 1024]) -> i32>(b"SteamAPI_InitFlat\0") {
            let mut message = [0 as c_char; 1024];
            let result = init(&mut message);
            if result != 0 {
                let said = CStr::from_ptr(message.as_ptr()).to_string_lossy();
                tracing::info!("{}: Steam is not running for this game ({result}: {said})", path.display());
            }
            return result == 0;
        }
        let started = library.get::<unsafe extern "C" fn() -> bool>(b"SteamAPI_Init\0").is_ok_and(|init| init());
        if !started {
            tracing::info!("{}: Steam is not running for this game", path.display());
        }
        started
    }
}

/// Text Steam gave, as Rust's.
pub(crate) fn text(pointer: *const c_char) -> String {
    if pointer.is_null() {
        return String::new();
    }
    // SAFETY: Steam's strings end in a nul, and stay until the next call of the kind, which is after this copy.
    unsafe { CStr::from_ptr(pointer).to_string_lossy().into_owned() }
}

/// Text for Steam: a nul ends it, so one inside cuts it short.
pub(crate) fn c_text(text: &str) -> CString {
    let end = text.find('\0').unwrap_or(text.len());
    CString::new(&text[..end]).expect("no nul before the end")
}

impl Steam {
    /// This player's Steam ID.
    pub fn me(&self) -> u64 {
        // SAFETY: as in `start`.
        unsafe { (self.fns.steam_id)(self.user) }
    }

    /// This player's name on Steam.
    pub fn my_name(&self) -> String {
        // SAFETY: as in `start`.
        text(unsafe { (self.fns.persona_name)(self.friends) })
    }

    /// Steam's name for the language the player set for this game, as
    /// `english` or `schinese`.
    pub fn game_language(&self) -> Option<String> {
        let language = self.language?;
        // SAFETY: as in `start`.
        (!self.apps.is_null()).then(|| text(unsafe { language(self.apps) })).filter(|name| !name.is_empty())
    }

    /// Takes every callback Steam has for the game, and the answers of
    /// asynchronous calls finished.
    pub(crate) fn pump(&self) -> Vec<Dispatched> {
        let Ok(_one) = self.pumping.lock() else { return Vec::new() };
        let mut taken = Vec::new();
        // SAFETY: as in `start`; each callback is read and copied between GetNextCallback and FreeLastCallback, as
        // Steamworks' steam_api.h shows.
        unsafe {
            (self.fns.run_frame)(self.pipe);
            let mut message = CallbackMsg { user: 0, callback: 0, param: std::ptr::null_mut(), size: 0 };
            while (self.fns.next_callback)(self.pipe, &mut message) {
                let bytes = if message.param.is_null() || message.size <= 0 {
                    &[][..]
                } else {
                    std::slice::from_raw_parts(message.param, message.size as usize)
                };
                match callbacks::parse(message.callback, bytes) {
                    Some(Callback::CallCompleted { call, callback, size }) if message.callback == CALL_COMPLETED => {
                        let mut answer = vec![0u8; size as usize];
                        let mut failed = false;
                        let got = (self.fns.call_result)(
                            self.pipe,
                            call,
                            answer.as_mut_ptr().cast(),
                            size as i32,
                            callback,
                            &mut failed,
                        );
                        let answer = (got && !failed).then(|| callbacks::parse(callback, &answer)).flatten();
                        taken.push(Dispatched::Answer { call, answer });
                    }
                    Some(callback) => taken.push(Dispatched::Callback(callback)),
                    None => {}
                }
                (self.fns.free_callback)(self.pipe);
            }
        }
        taken
    }
}
