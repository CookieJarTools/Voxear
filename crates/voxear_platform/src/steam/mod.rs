//! Lobbies on Steam: made, found and joined through Steam's matchmaking,
//! with the players' Steam names, the overlay's invitations, and the game's
//! packets through Steam's relay ([`SteamTransport`]).
//!
//! Steam keeps the lobby, so its owner leaving passes it on to another
//! member rather than ending it. Steam has no way for an owner to put a
//! member out, so the owner says so in the lobby's chat, and the member's
//! game leaves.
//!
//! What Steam does not keep of a lobby (its kind, whether it lets more in,
//! the owner's name for a search, the game it belongs to) is kept in its
//! data under keys of this provider's own, which no view shows.

mod api;
mod callbacks;
mod transport;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::net::SocketAddr;

use api::{Dispatched, c_text, text};
use callbacks::Callback;

pub use api::{Steam, get, library_path, open};
pub use transport::{STAND_IN_PORT, SteamTransport, stand_in, steam_id_of};

use crate::{
    Distance, Filter, JoinFailure, LeftReason, Lobbies, LobbyError, LobbyEvent, LobbyId, LobbyInfo, LobbyKind,
    LobbyOptions, LobbyQuery, LobbyView, MAX_LOBBY_DATA, MAX_MEMBER_DATA, MAX_MESSAGE, Member, MemberId, Provider,
    apply_entry, check_entry,
};

/// The game a lobby belongs to: its name and version, as its protocol id.
const PROTOCOL_KEY: &str = "vx:protocol";
/// The owner's name, for searches, which can't ask Steam who owns a lobby.
const OWNER_KEY: &str = "vx:owner";
const KIND_KEY: &str = "vx:kind";
/// Set while the owner lets no more in.
const CLOSED_KEY: &str = "vx:closed";
/// A member's data, all of it, under one key: Steam can't list a member's keys.
const MEMBER_KEY: &str = "vx:data";
const HIDDEN: [&str; 4] = [PROTOCOL_KEY, OWNER_KEY, KIND_KEY, CLOSED_KEY];

/// What a chat line that is not chat starts with: a nul, which typed text
/// never holds.
const CONTROL: u8 = 0;
/// "Leave": the owner puts the member whose Steam ID follows out.
const KICK: u8 = b'K';
/// The longest chat entry read.
const MOST_CHAT: usize = 4096;
/// `k_uAPICallInvalid`.
const NO_CALL: u64 = 0;

pub struct SteamLobbies {
    steam: &'static Steam,
    me: MemberId,
    name: String,
    protocol: String,
    state: State,
    events: VecDeque<LobbyEvent>,
    /// The searches asked, by their calls.
    finds: HashMap<u64, LobbyQuery>,
    /// The call making or joining a lobby, whose failing ends it.
    waiting: Option<u64>,
    /// A lobby made or joined after this game stopped asking, to leave as it comes.
    abandoned: Abandoned,
    /// Members this owner put out, put out again if they come back.
    kicked: HashSet<u64>,
}

enum State {
    Idle,
    Creating(LobbyOptions),
    Joining(LobbyId),
    In(LobbyView),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Abandoned {
    None,
    Made,
    Joined(LobbyId),
}

impl SteamLobbies {
    /// Lobbies on Steam for the game `protocol_id` names (its name and
    /// version), with Steam running for the game; none without.
    pub fn new(protocol_id: u64) -> Option<Self> {
        let steam = api::get()?;
        // SAFETY: as in api.rs's `start`. The relay is readied now, so the game's first packets need not wait for it.
        unsafe {
            if !steam.net_utils.is_null() {
                (steam.fns.init_relay)(steam.net_utils);
            }
        }
        Some(Self {
            steam,
            me: MemberId(steam.me()),
            name: crate::cut_name(&steam.my_name()),
            protocol: format!("{protocol_id:016x}"),
            state: State::Idle,
            events: VecDeque::new(),
            finds: HashMap::new(),
            waiting: None,
            abandoned: Abandoned::None,
            kicked: HashSet::new(),
        })
    }

    fn view(&self) -> Option<&LobbyView> {
        match &self.state {
            State::In(view) => Some(view),
            _ => None,
        }
    }

    fn owned(&self) -> Result<&LobbyView, LobbyError> {
        let view = self.view().ok_or(LobbyError::NotInLobby)?;
        if view.owner != self.me {
            return Err(LobbyError::NotOwner);
        }
        Ok(view)
    }

    // The calls into Steam, each as steam_api_flat.h says it takes.

    fn lobby_data(&self, lobby: u64) -> BTreeMap<String, String> {
        let mut data = BTreeMap::new();
        let mut key = [0 as std::ffi::c_char; 256];
        let mut value = vec![0 as std::ffi::c_char; 8192];
        let fns = &self.steam.fns;
        // SAFETY: as in api.rs's `start`; the buffers are as long as they are said to be.
        unsafe {
            for index in 0..(fns.data_count)(self.steam.matchmaking, lobby) {
                let read = (fns.data_by_index)(
                    self.steam.matchmaking,
                    lobby,
                    index,
                    key.as_mut_ptr(),
                    key.len() as i32,
                    value.as_mut_ptr(),
                    value.len() as i32,
                );
                if read {
                    data.insert(text(key.as_ptr()), text(value.as_ptr()));
                }
            }
        }
        data
    }

    fn set_steam_data(&self, lobby: u64, key: &str, value: &str) {
        let (key_text, value_text) = (c_text(key), c_text(value));
        // SAFETY: as in api.rs's `start`.
        unsafe {
            if value.is_empty() {
                (self.steam.fns.delete_lobby_data)(self.steam.matchmaking, lobby, key_text.as_ptr());
            } else {
                (self.steam.fns.set_lobby_data)(self.steam.matchmaking, lobby, key_text.as_ptr(), value_text.as_ptr());
            }
        }
    }

    fn member_name(&self, member: u64) -> String {
        if member == self.me.0 {
            return self.name.clone();
        }
        // SAFETY: as in api.rs's `start`.
        crate::cut_name(&text(unsafe { (self.steam.fns.friend_name)(self.steam.friends, member) }))
    }

    fn leave_steam_lobby(&self, lobby: u64) {
        // SAFETY: as in api.rs's `start`.
        unsafe { (self.steam.fns.leave_lobby)(self.steam.matchmaking, lobby) }
    }

    fn send_chat(&self, lobby: u64, bytes: &[u8]) -> bool {
        // SAFETY: as in api.rs's `start`.
        unsafe { (self.steam.fns.send_chat)(self.steam.matchmaking, lobby, bytes.as_ptr().cast(), bytes.len() as i32) }
    }

    /// The lobby `lobby` as Steam has it now, with `kind` where Steam's
    /// data does not say.
    fn read_view(&self, lobby: u64, kind: LobbyKind) -> LobbyView {
        let fns = &self.steam.fns;
        let matchmaking = self.steam.matchmaking;
        let data = self.lobby_data(lobby);
        let member_key = c_text(MEMBER_KEY);
        // SAFETY: as in api.rs's `start`.
        let (owner, max_members, ids) = unsafe {
            let ids: Vec<u64> = (0..(fns.member_count)(matchmaking, lobby))
                .map(|index| (fns.member_by_index)(matchmaking, lobby, index))
                .collect();
            ((fns.lobby_owner)(matchmaking, lobby), (fns.member_limit)(matchmaking, lobby), ids)
        };
        let mut members: Vec<Member> = ids
            .into_iter()
            .map(|id| {
                // SAFETY: as in api.rs's `start`.
                let said = text(unsafe { (fns.member_data)(matchmaking, lobby, id, member_key.as_ptr()) });
                Member { id: MemberId(id), name: self.member_name(id), data: decode_member_data(&said) }
            })
            .collect();
        members.sort_by_key(|member| member.id.0 != owner);
        LobbyView {
            id: LobbyId(lobby),
            kind: data.get(KIND_KEY).map_or(kind, |name| kind_named(name)),
            owner: MemberId(owner),
            max_members: max_members.clamp(0, i32::from(u16::MAX)) as u16,
            joinable: !data.contains_key(CLOSED_KEY),
            data: visible(data),
            members,
        }
    }

    /// Reads the lobby again after Steam said it changed, and takes up
    /// owning it where Steam passed it to this game.
    fn refresh(&mut self) {
        let State::In(view) = &self.state else { return };
        let was_owner = view.owner == self.me;
        let fresh = self.read_view(view.id.0, view.kind);
        if !was_owner && fresh.owner == self.me {
            tracing::info!("the lobby's owner left; it passed to this game");
            self.set_steam_data(fresh.id.0, OWNER_KEY, &self.name);
        }
        self.state = State::In(fresh);
    }

    fn handle(&mut self, dispatched: Dispatched) {
        match dispatched {
            Dispatched::Answer { call, answer } => {
                if let Some(query) = self.finds.remove(&call) {
                    let count = match answer {
                        Some(Callback::LobbyMatchList { count }) => count,
                        _ => 0,
                    };
                    let found = self.found(count, &query);
                    self.events.push_back(LobbyEvent::Found(found));
                } else if self.waiting == Some(call) {
                    match answer {
                        Some(Callback::LobbyCreated { result, lobby }) => self.created(result, lobby),
                        Some(Callback::LobbyEnter { lobby, response }) => self.entered(lobby, response),
                        _ => self.failed_to_enter(),
                    }
                }
            }
            Dispatched::Callback(callback) => self.on(callback),
        }
    }

    fn on(&mut self, callback: Callback) {
        let current = self.view().map(|view| view.id.0);
        match callback {
            Callback::LobbyCreated { result, lobby } => self.created(result, lobby),
            Callback::LobbyEnter { lobby, response } => self.entered(lobby, response),
            Callback::LobbyDataUpdate { lobby, .. } if Some(lobby) == current => {
                self.refresh();
                self.events.push_back(LobbyEvent::Changed);
            }
            Callback::LobbyChatUpdate { lobby, changed, change } if Some(lobby) == current => {
                if change & callbacks::MEMBER_ENTERED != 0 {
                    self.events.push_back(LobbyEvent::MemberJoined(MemberId(changed)));
                    if self.kicked.contains(&changed) && self.owned().is_ok() {
                        self.send_chat(lobby, &kick_message(changed));
                    }
                }
                if change & callbacks::MEMBER_GONE != 0 {
                    self.events.push_back(LobbyEvent::MemberLeft(MemberId(changed)));
                }
                self.refresh();
                self.events.push_back(LobbyEvent::Changed);
            }
            Callback::LobbyChatMsg { lobby, user, chat } if Some(lobby) == current => self.chat(lobby, user, chat),
            Callback::LobbyKicked { lobby } if Some(lobby) == current => {
                self.state = State::Idle;
                self.events.push_back(LobbyEvent::Left(LeftReason::Lost));
            }
            Callback::GameLobbyJoinRequested { lobby } => {
                tracing::info!("joining lobby {} from Steam", LobbyId(lobby).code());
                if current == Some(lobby) {
                    return;
                }
                if matches!(self.state, State::Creating(_) | State::Joining(_)) {
                    tracing::warn!("already making or joining a lobby; Steam's invitation waits");
                    return;
                }
                self.leave();
                let _ = self.join(LobbyId(lobby));
            }
            Callback::SessionRequest { from } => {
                let member = |lobbies: &Self| lobbies.view().is_some_and(|view| view.member(MemberId(from)).is_some());
                // Someone who just came in may not be in the view yet.
                if !member(self) {
                    self.refresh();
                }
                let known = member(self);
                if known {
                    let identity = callbacks::identity(from);
                    // SAFETY: as in api.rs's `start`.
                    unsafe { (self.steam.fns.accept_session)(self.steam.messages, identity.as_ptr()) };
                } else {
                    tracing::debug!("Steam user {from} sent packets but is not in the lobby; not answered");
                }
            }
            _ => {}
        }
    }

    fn created(&mut self, result: i32, lobby: u64) {
        if self.abandoned == Abandoned::Made {
            self.abandoned = Abandoned::None;
            if result == callbacks::RESULT_OK {
                self.leave_steam_lobby(lobby);
            }
            return;
        }
        let State::Creating(options) = std::mem::replace(&mut self.state, State::Idle) else { return };
        self.waiting = None;
        if result != callbacks::RESULT_OK || lobby == 0 {
            tracing::warn!("Steam did not make the lobby (result {result})");
            self.events.push_back(LobbyEvent::JoinFailed(JoinFailure::NotFound));
            return;
        }
        self.set_steam_data(lobby, PROTOCOL_KEY, &self.protocol);
        self.set_steam_data(lobby, OWNER_KEY, &self.name);
        self.set_steam_data(lobby, KIND_KEY, kind_name(options.kind));
        for (key, value) in &options.data {
            self.set_steam_data(lobby, key, value);
        }
        // SAFETY: as in api.rs's `start`.
        unsafe { (self.steam.fns.set_joinable)(self.steam.matchmaking, lobby, true) };
        self.kicked.clear();
        self.state = State::In(self.read_view(lobby, options.kind));
        // Steam's data comes back later; what was set is known now.
        if let State::In(view) = &mut self.state {
            view.data = options.data.clone();
        }
        self.events.push_back(LobbyEvent::Created(LobbyId(lobby)));
    }

    fn entered(&mut self, lobby: u64, response: u32) {
        if self.abandoned == Abandoned::Joined(LobbyId(lobby)) {
            self.abandoned = Abandoned::None;
            if response == callbacks::ENTERED {
                self.leave_steam_lobby(lobby);
            }
            return;
        }
        if !matches!(self.state, State::Joining(joining) if joining.0 == lobby) {
            return;
        }
        self.waiting = None;
        if response != callbacks::ENTERED {
            self.state = State::Idle;
            self.events.push_back(LobbyEvent::JoinFailed(join_failure(response)));
            return;
        }
        let data = self.lobby_data(lobby);
        if data.get(PROTOCOL_KEY) != Some(&self.protocol) {
            self.leave_steam_lobby(lobby);
            self.state = State::Idle;
            self.events.push_back(LobbyEvent::JoinFailed(JoinFailure::OtherGame));
            return;
        }
        self.kicked.clear();
        self.state = State::In(self.read_view(lobby, LobbyKind::default()));
        self.events.push_back(LobbyEvent::Joined(LobbyId(lobby)));
    }

    fn failed_to_enter(&mut self) {
        self.waiting = None;
        match self.state {
            State::Creating(_) => tracing::warn!("Steam did not make the lobby"),
            State::Joining(_) => {}
            _ => return,
        }
        self.state = State::Idle;
        self.events.push_back(LobbyEvent::JoinFailed(JoinFailure::NotFound));
    }

    fn chat(&mut self, lobby: u64, user: u64, chat: i32) {
        let mut bytes = vec![0u8; MOST_CHAT];
        let mut from = 0u64;
        let mut kind = 0i32;
        // SAFETY: as in api.rs's `start`; the buffer is as long as it is said to be.
        let length = unsafe {
            (self.steam.fns.chat_entry)(
                self.steam.matchmaking,
                lobby,
                chat,
                &mut from,
                bytes.as_mut_ptr().cast(),
                bytes.len() as i32,
                &mut kind,
            )
        };
        if kind != callbacks::CHAT_MESSAGE || length <= 0 {
            return;
        }
        bytes.truncate(length as usize);
        let owner = self.view().map(|view| view.owner.0);
        match read_chat(&bytes) {
            Some(Chat::Kick(target)) if target == self.me.0 && Some(user) == owner => {
                self.leave_steam_lobby(lobby);
                self.state = State::Idle;
                self.events.push_back(LobbyEvent::Left(LeftReason::Kicked));
            }
            Some(Chat::Text(text)) => self.events.push_back(LobbyEvent::Message { from: MemberId(user), text }),
            _ => {}
        }
    }

    /// The lobbies a search found, as Steam lists them.
    fn found(&self, count: u32, query: &LobbyQuery) -> Vec<LobbyInfo> {
        let fns = &self.steam.fns;
        let matchmaking = self.steam.matchmaking;
        let mut found = Vec::new();
        for index in 0..count as i32 {
            // SAFETY: as in api.rs's `start`.
            let (lobby, members, max_members) = unsafe {
                let lobby = (fns.lobby_by_index)(matchmaking, index);
                (lobby, (fns.member_count)(matchmaking, lobby), (fns.member_limit)(matchmaking, lobby))
            };
            let data = self.lobby_data(lobby);
            if lobby == 0 || data.get(PROTOCOL_KEY) != Some(&self.protocol) || data.contains_key(CLOSED_KEY) {
                continue;
            }
            let info = LobbyInfo {
                id: LobbyId(lobby),
                owner_name: data.get(OWNER_KEY).cloned().unwrap_or_default(),
                members: members.clamp(0, i32::from(u16::MAX)) as u16,
                max_members: max_members.clamp(0, i32::from(u16::MAX)) as u16,
                data: visible(data),
            };
            if query.matches(&info) {
                found.push(info);
            }
        }
        found.truncate(query.most);
        found
    }
}

impl Lobbies for SteamLobbies {
    fn provider(&self) -> Provider {
        Provider::Steam
    }

    fn me(&self) -> MemberId {
        self.me
    }

    fn my_name(&self) -> &str {
        &self.name
    }

    fn set_my_name(&mut self, _name: &str) -> bool {
        false
    }

    fn update(&mut self, _now: f64) {
        for dispatched in self.steam.pump() {
            self.handle(dispatched);
        }
    }

    fn create(&mut self, options: LobbyOptions) -> Result<(), LobbyError> {
        if !matches!(self.state, State::Idle) {
            return Err(LobbyError::Busy);
        }
        let mut data = BTreeMap::new();
        for (key, value) in &options.data {
            check_entry(&data, key, value, MAX_LOBBY_DATA)?;
            apply_entry(&mut data, key, value);
        }
        let max = i32::from(options.max_members.clamp(1, 250));
        // SAFETY: as in api.rs's `start`.
        let call = unsafe { (self.steam.fns.create_lobby)(self.steam.matchmaking, kind_number(options.kind), max) };
        if call == NO_CALL {
            return Err(LobbyError::Unavailable);
        }
        self.abandoned = Abandoned::None;
        self.waiting = Some(call);
        self.state = State::Creating(LobbyOptions { data, ..options });
        Ok(())
    }

    fn find(&mut self, query: LobbyQuery) {
        let fns = &self.steam.fns;
        let matchmaking = self.steam.matchmaking;
        // SAFETY: as in api.rs's `start`.
        let call = unsafe {
            let (key, protocol) = (c_text(PROTOCOL_KEY), c_text(&self.protocol));
            (fns.text_filter)(matchmaking, key.as_ptr(), protocol.as_ptr(), EQUAL);
            for filter in &query.filters {
                match steam_filter(filter) {
                    SteamFilter::Text(key, value, comparison) => {
                        let (key, value) = (c_text(&key), c_text(&value));
                        (fns.text_filter)(matchmaking, key.as_ptr(), value.as_ptr(), comparison);
                    }
                    SteamFilter::Number(key, value, comparison) => {
                        (fns.number_filter)(matchmaking, c_text(&key).as_ptr(), value, comparison);
                    }
                }
            }
            if query.free > 0 {
                (fns.slots_filter)(matchmaking, i32::from(query.free));
            }
            (fns.distance_filter)(matchmaking, distance_number(query.distance));
            (fns.count_filter)(matchmaking, query.most.clamp(1, 500) as i32);
            (fns.request_list)(matchmaking)
        };
        if call == NO_CALL {
            self.events.push_back(LobbyEvent::Found(Vec::new()));
        } else {
            self.finds.insert(call, query);
        }
    }

    fn join(&mut self, lobby: LobbyId) -> Result<(), LobbyError> {
        if !matches!(self.state, State::Idle) {
            return Err(LobbyError::Busy);
        }
        // SAFETY: as in api.rs's `start`.
        let call = unsafe { (self.steam.fns.join_lobby)(self.steam.matchmaking, lobby.0) };
        if call == NO_CALL {
            return Err(LobbyError::Unavailable);
        }
        self.abandoned = Abandoned::None;
        self.waiting = Some(call);
        self.state = State::Joining(lobby);
        Ok(())
    }

    fn leave(&mut self) {
        self.waiting = None;
        match std::mem::replace(&mut self.state, State::Idle) {
            State::In(view) => {
                self.leave_steam_lobby(view.id.0);
                self.events.push_back(LobbyEvent::Left(LeftReason::Left));
            }
            State::Creating(_) => self.abandoned = Abandoned::Made,
            State::Joining(lobby) => self.abandoned = Abandoned::Joined(lobby),
            State::Idle => {}
        }
    }

    fn lobby(&self) -> Option<&LobbyView> {
        self.view()
    }

    fn is_busy(&self) -> bool {
        matches!(self.state, State::Creating(_) | State::Joining(_))
    }

    fn set_data(&mut self, key: &str, value: &str) -> Result<(), LobbyError> {
        let view = self.owned()?;
        check_entry(&view.data, key, value, MAX_LOBBY_DATA)?;
        let lobby = view.id.0;
        self.set_steam_data(lobby, key, value);
        if let State::In(view) = &mut self.state {
            apply_entry(&mut view.data, key, value);
        }
        Ok(())
    }

    fn set_member_data(&mut self, key: &str, value: &str) -> Result<(), LobbyError> {
        let me = self.me;
        let State::In(view) = &mut self.state else { return Err(LobbyError::NotInLobby) };
        let lobby = view.id.0;
        let mine = view.members.iter_mut().find(|member| member.id == me).ok_or(LobbyError::NotInLobby)?;
        check_entry(&mine.data, key, value, MAX_MEMBER_DATA)?;
        apply_entry(&mut mine.data, key, value);
        let (key, value) = (c_text(MEMBER_KEY), c_text(&encode_member_data(&mine.data)));
        // SAFETY: as in api.rs's `start`.
        unsafe { (self.steam.fns.set_member_data)(self.steam.matchmaking, lobby, key.as_ptr(), value.as_ptr()) };
        Ok(())
    }

    fn set_joinable(&mut self, joinable: bool) -> Result<(), LobbyError> {
        let lobby = self.owned()?.id.0;
        // SAFETY: as in api.rs's `start`.
        unsafe { (self.steam.fns.set_joinable)(self.steam.matchmaking, lobby, joinable) };
        self.set_steam_data(lobby, CLOSED_KEY, if joinable { "" } else { "1" });
        if let State::In(view) = &mut self.state {
            view.joinable = joinable;
        }
        Ok(())
    }

    fn send_message(&mut self, text: &str) -> Result<(), LobbyError> {
        let lobby = self.view().ok_or(LobbyError::NotInLobby)?.id.0;
        let text = text.trim_start_matches('\0');
        if text.len() > MAX_MESSAGE {
            return Err(LobbyError::TooLong);
        }
        if !self.send_chat(lobby, text.as_bytes()) {
            return Err(LobbyError::Unavailable);
        }
        Ok(())
    }

    fn kick(&mut self, member: MemberId) -> Result<(), LobbyError> {
        let lobby = self.owned()?.id.0;
        if member == self.me {
            return Err(LobbyError::NotOwner);
        }
        self.kicked.insert(member.0);
        if !self.send_chat(lobby, &kick_message(member.0)) {
            return Err(LobbyError::Unavailable);
        }
        Ok(())
    }

    fn invite(&mut self) -> Result<(), LobbyError> {
        let lobby = self.view().ok_or(LobbyError::NotInLobby)?.id.0;
        // SAFETY: as in api.rs's `start`.
        unsafe { (self.steam.fns.invite_dialog)(self.steam.friends, lobby) };
        Ok(())
    }

    fn take_event(&mut self) -> Option<LobbyEvent> {
        self.events.pop_front()
    }

    fn game_address(&self, _port: u16) -> Option<SocketAddr> {
        self.view().map(|view| stand_in(view.owner.0))
    }

    fn transport(&self) -> Option<Box<dyn voxear_net::Transport>> {
        SteamTransport::open().map(|transport| Box::new(transport) as Box<dyn voxear_net::Transport>)
    }
}

/// `ELobbyComparison`'s values.
const EQUAL: i32 = 0;
const NOT_EQUAL: i32 = 3;
const LESS: i32 = -1;
const GREATER: i32 = 1;

/// A search's filter, as Steam's matchmaking takes it.
#[derive(Debug, PartialEq, Eq)]
enum SteamFilter {
    Text(String, String, i32),
    Number(String, i32, i32),
}

fn steam_filter(filter: &Filter) -> SteamFilter {
    let number = |value: i64| value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    match filter {
        Filter::Equals(key, value) => SteamFilter::Text(key.clone(), value.clone(), EQUAL),
        Filter::NotEquals(key, value) => SteamFilter::Text(key.clone(), value.clone(), NOT_EQUAL),
        Filter::Below(key, value) => SteamFilter::Number(key.clone(), number(*value), LESS),
        Filter::Above(key, value) => SteamFilter::Number(key.clone(), number(*value), GREATER),
    }
}

/// `ELobbyType`.
fn kind_number(kind: LobbyKind) -> i32 {
    match kind {
        LobbyKind::Private => 0,
        LobbyKind::FriendsOnly => 1,
        LobbyKind::Public => 2,
    }
}

fn kind_name(kind: LobbyKind) -> &'static str {
    match kind {
        LobbyKind::Private => "private",
        LobbyKind::FriendsOnly => "friends_only",
        LobbyKind::Public => "public",
    }
}

fn kind_named(name: &str) -> LobbyKind {
    match name {
        "private" => LobbyKind::Private,
        "public" => LobbyKind::Public,
        _ => LobbyKind::FriendsOnly,
    }
}

/// `ELobbyDistanceFilter`.
fn distance_number(distance: Distance) -> i32 {
    match distance {
        Distance::Near => 0,
        Distance::Default => 1,
        Distance::Far => 2,
        Distance::Worldwide => 3,
    }
}

/// Why Steam did not let this game in, by its `EChatRoomEnterResponse`.
fn join_failure(response: u32) -> JoinFailure {
    match response {
        2 => JoinFailure::NotFound,
        4 => JoinFailure::Full,
        _ => JoinFailure::Closed,
    }
}

/// The lobby's data without this provider's own keys.
fn visible(mut data: BTreeMap<String, String>) -> BTreeMap<String, String> {
    data.retain(|key, _| !HIDDEN.contains(&key.as_str()));
    data
}

/// A line of the lobby's chat.
#[derive(Debug, PartialEq, Eq)]
enum Chat {
    Text(String),
    /// The owner puts this Steam ID out.
    Kick(u64),
}

fn kick_message(member: u64) -> Vec<u8> {
    let mut bytes = vec![CONTROL, KICK];
    bytes.extend_from_slice(&member.to_le_bytes());
    bytes
}

fn read_chat(bytes: &[u8]) -> Option<Chat> {
    match bytes {
        [CONTROL, KICK, id @ ..] => Some(Chat::Kick(u64::from_le_bytes(id.try_into().ok()?))),
        [CONTROL, ..] => None,
        text => Some(Chat::Text(String::from_utf8_lossy(text).into_owned())),
    }
}

/// A member's data as one line: `key=value` entries a line each, with `%`,
/// `=`, line ends and nuls written as `%` and their number in hex.
fn encode_member_data(data: &BTreeMap<String, String>) -> String {
    let escape = |text: &str| {
        let mut written = String::with_capacity(text.len());
        for c in text.chars() {
            match c {
                '%' | '=' | '\n' | '\0' => written.push_str(&format!("%{:02X}", c as u32)),
                c => written.push(c),
            }
        }
        written
    };
    data.iter().map(|(key, value)| format!("{}={}", escape(key), escape(value))).collect::<Vec<_>>().join("\n")
}

fn decode_member_data(text: &str) -> BTreeMap<String, String> {
    let unescape = |text: &str| {
        let mut read = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find('%') {
            read.push_str(&rest[..at]);
            let code = rest.get(at + 1..at + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok());
            match code {
                Some(code) => {
                    read.push(code as char);
                    rest = &rest[at + 3..];
                }
                None => {
                    read.push('%');
                    rest = &rest[at + 1..];
                }
            }
        }
        read.push_str(rest);
        read
    };
    text.lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (unescape(key), unescape(value)))
        .filter(|(key, value)| !key.is_empty() && !value.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_data_reads_back_as_written() {
        let data: BTreeMap<String, String> = [
            ("ready".to_string(), "true".to_string()),
            ("odd=key%".to_string(), "line\nbreak = 100%".to_string()),
            ("name".to_string(), "Zoë".to_string()),
        ]
        .into();
        let written = encode_member_data(&data);
        assert!(!written.contains('\0'));
        assert_eq!(written.lines().count(), 3, "one line an entry");
        assert_eq!(decode_member_data(&written), data);
        assert!(decode_member_data("").is_empty());
        assert_eq!(decode_member_data("a=50%"), [("a".to_string(), "50%".to_string())].into(), "a stray % stays");
    }

    #[test]
    fn kicks_are_told_apart_from_chat() {
        let id = 76_561_197_960_287_930;
        assert_eq!(read_chat(&kick_message(id)), Some(Chat::Kick(id)));
        assert_eq!(read_chat(b"gg"), Some(Chat::Text("gg".into())));
        assert_eq!(read_chat(&[CONTROL, b'?']), None, "control lines not known are passed by");
        assert_eq!(read_chat(&[CONTROL, KICK, 1, 2]), None, "a cut short kick is passed by");
    }

    #[test]
    fn searches_and_lobbies_are_put_as_steam_has_them() {
        assert_eq!(
            steam_filter(&Filter::Equals("mode".into(), "coop".into())),
            SteamFilter::Text("mode".into(), "coop".into(), EQUAL)
        );
        assert_eq!(
            steam_filter(&Filter::NotEquals("m".into(), "x".into())),
            SteamFilter::Text("m".into(), "x".into(), NOT_EQUAL)
        );
        assert_eq!(steam_filter(&Filter::Below("level".into(), 5)), SteamFilter::Number("level".into(), 5, LESS));
        assert_eq!(
            steam_filter(&Filter::Above("score".into(), i64::MAX)),
            SteamFilter::Number("score".into(), i32::MAX, GREATER),
            "held to Steam's 32 bits"
        );
        for kind in [LobbyKind::Public, LobbyKind::FriendsOnly, LobbyKind::Private] {
            assert_eq!(kind_named(kind_name(kind)), kind);
        }
        assert_eq!(kind_number(LobbyKind::Public), 2);
        assert_eq!(distance_number(Distance::Worldwide), 3);
        assert_eq!(join_failure(2), JoinFailure::NotFound);
        assert_eq!(join_failure(4), JoinFailure::Full);
        assert_eq!(join_failure(3), JoinFailure::Closed);
    }

    #[test]
    fn this_providers_own_keys_are_not_shown() {
        let data: BTreeMap<String, String> =
            [(PROTOCOL_KEY, "1"), (OWNER_KEY, "Ada"), (KIND_KEY, "public"), (CLOSED_KEY, "1"), ("mode", "coop")]
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
        assert_eq!(visible(data), [("mode".to_string(), "coop".to_string())].into());
    }

    #[test]
    fn without_steam_there_are_no_steam_lobbies() {
        // No Steamworks library is named here, so Steam was never started.
        if library_path().is_none() {
            assert!(SteamLobbies::new(7).is_none());
            assert!(SteamTransport::open().is_none());
        }
    }
}
