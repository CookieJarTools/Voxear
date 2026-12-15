//! Lobbies on the local network, with no store. A lobby's owner holds it:
//! its game is a small `voxear_net` server, which members join over the
//! same encrypted connections a game is played over, and it tells every
//! member the whole lobby whenever anything in it changes. Games looking
//! for lobbies ask on the network ([`Discovery`]) and each owner answers.
//!
//! Leaving, the owner ends the lobby: on the local network there is no one
//! else to hold it.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::net::{Ipv4Addr, SocketAddr};

use voxear_net::{
    Channel, Client, ClientId, ClientState, ConnectFailure, ConnectToken, ConnectionConfig, DisconnectReason, Key,
    MAX_DATAGRAM, Server, ServerConfig, ServerEvent, TokenRequest, Transport, USER_DATA_BYTES, unix_seconds,
};

use crate::discovery::Discovery;
use crate::wire::{Reader, Writer};
use crate::{
    JoinFailure, LeftReason, LobbyError, LobbyEvent, LobbyId, LobbyInfo, LobbyKind, LobbyOptions, LobbyQuery,
    LobbyView, MAX_LOBBY_DATA, MAX_MEMBER_DATA, MAX_MESSAGE, Member, MemberId, Provider, apply_entry, check_entry,
    cut_name,
};

/// What every discovery packet starts with.
const MAGIC: &[u8; 4] = b"VXLB";
const ASK: u8 = 1;
const OFFER: u8 = 2;

// Messages from the owner.
const STATE: u8 = 1;
const CHAT: u8 = 2;
const REFUSED: u8 = 3;
const KICKED: u8 = 4;
// Messages from a member.
const MEMBER_DATA: u8 = 10;
const SAY: u8 = 11;

/// How long a search listens for answers, in seconds.
const SEARCH_SECONDS: f64 = 0.6;
/// How long joining a lobby by its code asks for it before giving up.
const LOOK_SECONDS: f64 = 3.0;
/// How often a question is asked again, as one may be lost.
const ASK_AGAIN: f64 = 0.25;
/// How long a member put out has to hear why before its connection ends.
const PUT_OUT_AFTER: f64 = 0.5;
/// How long either end waits without hearing from the other.
const TIMEOUT_SECONDS: i32 = 10;

/// A function that opens the connection a lobby is held or joined over: a
/// UDP socket on any port, or a test's network in memory.
pub type OpenLink = Box<dyn FnMut() -> io::Result<Box<dyn Transport>> + Send + Sync>;

pub struct LocalLobbies {
    me: MemberId,
    name: String,
    protocol_id: u64,
    key: Key,
    open_link: OpenLink,
    discovery: Box<dyn Discovery>,
    now: f64,
    state: State,
    events: VecDeque<LobbyEvent>,
    search: Option<Search>,
    /// Where each lobby found is held.
    known: HashMap<LobbyId, SocketAddr>,
}

enum State {
    Idle,
    Owning(Box<Owning>),
    /// Asking where a lobby named by its code is.
    Looking {
        lobby: LobbyId,
        started: f64,
        asked: f64,
    },
    Member(Box<Membership>),
}

struct Owning {
    server: Server,
    view: LobbyView,
    /// Members to put out once they have heard why.
    putting_out: Vec<(ClientId, f64)>,
    changed: bool,
}

struct Membership {
    lobby: LobbyId,
    client: Client,
    /// None until the owner first tells the lobby.
    view: Option<LobbyView>,
    kicked: bool,
}

struct Search {
    query: LobbyQuery,
    started: f64,
    asked: f64,
    found: Vec<LobbyInfo>,
}

impl LocalLobbies {
    /// Lobbies for the game `protocol_id` names (its name and version), as
    /// `name`, found through `discovery` and held or joined over what
    /// `open_link` opens.
    pub fn new(protocol_id: u64, name: &str, discovery: Box<dyn Discovery>, open_link: OpenLink) -> Self {
        Self {
            me: MemberId(random_u64()),
            name: cut_name(name),
            protocol_id,
            key: lobby_key(protocol_id),
            open_link,
            discovery,
            now: 0.0,
            state: State::Idle,
            events: VecDeque::new(),
            search: None,
            known: HashMap::new(),
        }
    }

    /// Lobbies on the local network: found on the multicast group's `port`,
    /// held over UDP on any free port.
    pub fn on_network(protocol_id: u64, name: &str, port: u16) -> io::Result<Self> {
        let discovery = crate::MulticastDiscovery::new(port)?;
        let open_link: OpenLink = Box::new(|| {
            let socket = voxear_net::UdpTransport::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)))?;
            Ok(Box::new(socket) as Box<dyn Transport>)
        });
        Ok(Self::new(protocol_id, name, Box::new(discovery), open_link))
    }

    fn protocol(&self) -> u64 {
        lobby_protocol(self.protocol_id)
    }

    fn answer_questions(&mut self) {
        let mut buffer = [0u8; MAX_DATAGRAM];
        while let Some((n, from)) = self.discovery.question(&mut buffer) {
            let State::Owning(owning) = &self.state else { continue };
            let mut r = Reader(&buffer[..n]);
            if r.0.get(..4) != Some(MAGIC) {
                continue;
            }
            r.0 = &r.0[4..];
            let (Some(ASK), Some(protocol), Some(wanted)) = (r.u8(), r.u64(), r.u64()) else { continue };
            let view = &owning.view;
            let asked_for = wanted == view.id.0;
            let open = wanted == 0 && view.kind != LobbyKind::Private && view.joinable;
            if protocol != self.protocol_id || !(asked_for || open) {
                continue;
            }
            let mut w = Writer::default();
            w.0.extend_from_slice(MAGIC);
            w.u8(OFFER)
                .u64(self.protocol_id)
                .u64(view.id.0)
                .u16(owning.server.local_addr().port())
                .u16(view.members.len() as u16)
                .u16(view.max_members)
                .text(&view.members[0].name)
                .map(&view.data);
            self.discovery.reply(from, &w.0);
        }
    }

    fn ask(&mut self, wanted: u64) {
        let mut w = Writer::default();
        w.0.extend_from_slice(MAGIC);
        w.u8(ASK).u64(self.protocol_id).u64(wanted);
        self.discovery.ask(&w.0);
    }

    fn take_answers(&mut self) {
        let mut buffer = [0u8; MAX_DATAGRAM];
        while let Some((n, from)) = self.discovery.answer(&mut buffer) {
            let mut r = Reader(&buffer[..n]);
            if r.0.get(..4) != Some(MAGIC) {
                continue;
            }
            r.0 = &r.0[4..];
            let read = (|| {
                let (OFFER, protocol) = (r.u8()?, r.u64()?) else { return None };
                let id = LobbyId(r.u64()?);
                let port = r.u16()?;
                let (members, max_members) = (r.u16()?, r.u16()?);
                let owner_name = r.text()?;
                let data = r.map()?;
                Some((protocol, port, LobbyInfo { id, owner_name, members, max_members, data }))
            })();
            let Some((protocol, port, info)) = read else { continue };
            if protocol != self.protocol_id {
                continue;
            }
            self.known.insert(info.id, SocketAddr::new(from.ip(), port));
            let own = matches!(&self.state, State::Owning(owning) if owning.view.id == info.id);
            if let Some(search) = &mut self.search
                && !own
                && search.query.matches(&info)
                && !search.found.iter().any(|found| found.id == info.id)
            {
                search.found.push(info);
            }
        }
    }

    fn connect(&mut self, lobby: LobbyId, address: SocketAddr) {
        let mut user_data = [0u8; USER_DATA_BYTES];
        user_data[..8].copy_from_slice(&self.me.0.to_le_bytes());
        user_data[8] = self.name.len() as u8;
        user_data[9..9 + self.name.len()].copy_from_slice(self.name.as_bytes());
        let token = ConnectToken::generate(TokenRequest {
            protocol_id: self.protocol(),
            private_key: &self.key,
            client_id: self.me.0,
            user_data,
            servers: vec![address],
            expire_seconds: 30,
            timeout_seconds: TIMEOUT_SECONDS,
            now_unix: unix_seconds() as u64,
        })
        .expect("a token naming one server");
        let link = match (self.open_link)() {
            Ok(link) => link,
            Err(error) => {
                tracing::warn!("joining a lobby: {error}");
                self.events.push_back(LobbyEvent::JoinFailed(JoinFailure::NotFound));
                self.state = State::Idle;
                return;
            }
        };
        let client = Client::new(token, link, ConnectionConfig::default(), self.now);
        self.state = State::Member(Box::new(Membership { lobby, client, view: None, kicked: false }));
    }

    fn update_owning(owning: &mut Owning, now: f64, events: &mut VecDeque<LobbyEvent>) {
        owning.server.update(now);
        for event in owning.server.take_events() {
            match event {
                ServerEvent::Connected { client, user_data } => {
                    if !owning.view.joinable {
                        let _ = owning.server.send(client, Channel::RELIABLE, &[REFUSED]);
                        owning.putting_out.push((client, now + PUT_OUT_AFTER));
                        continue;
                    }
                    let len = (user_data[8] as usize).min(USER_DATA_BYTES - 9);
                    let name = String::from_utf8_lossy(&user_data[9..9 + len]).into_owned();
                    let id = MemberId(client.0);
                    owning.view.members.push(Member { id, name, data: Default::default() });
                    events.push_back(LobbyEvent::MemberJoined(id));
                    owning.changed = true;
                }
                ServerEvent::Disconnected { client, .. } => {
                    let id = MemberId(client.0);
                    let before = owning.view.members.len();
                    owning.view.members.retain(|member| member.id != id);
                    if owning.view.members.len() != before {
                        events.push_back(LobbyEvent::MemberLeft(id));
                        owning.changed = true;
                    }
                }
            }
        }
        let members: Vec<MemberId> = owning.view.members.iter().skip(1).map(|member| member.id).collect();
        for id in members {
            while let Some(message) = owning.server.receive(ClientId(id.0), Channel::RELIABLE) {
                let mut r = Reader(&message);
                match r.u8() {
                    Some(MEMBER_DATA) => {
                        let (Some(key), Some(value)) = (r.text(), r.text()) else { continue };
                        let Some(member) = owning.view.members.iter_mut().find(|member| member.id == id) else {
                            continue;
                        };
                        if check_entry(&member.data, &key, &value, MAX_MEMBER_DATA).is_ok() {
                            apply_entry(&mut member.data, &key, &value);
                            owning.changed = true;
                        }
                    }
                    Some(SAY) => {
                        let Some(text) = r.text().filter(|text| text.len() <= MAX_MESSAGE) else { continue };
                        Self::chat(owning, id, &text, events);
                    }
                    _ => {}
                }
            }
        }
        let due: Vec<ClientId> =
            owning.putting_out.iter().filter(|(_, at)| *at <= now).map(|(client, _)| *client).collect();
        owning.putting_out.retain(|(_, at)| *at > now);
        for client in due {
            owning.server.disconnect(client);
        }
        if std::mem::take(&mut owning.changed) {
            events.push_back(LobbyEvent::Changed);
            let mut w = Writer::default();
            w.u8(STATE);
            write_view(&mut w, &owning.view);
            for member in owning.view.members.iter().skip(1) {
                let _ = owning.server.send(ClientId(member.id.0), Channel::RELIABLE, &w.0);
            }
        }
        owning.server.flush(now);
    }

    /// A line of chat from `from`, heard here and sent to every member.
    fn chat(owning: &mut Owning, from: MemberId, text: &str, events: &mut VecDeque<LobbyEvent>) {
        events.push_back(LobbyEvent::Message { from, text: text.to_string() });
        let mut w = Writer::default();
        w.u8(CHAT).u64(from.0).text(text);
        for member in owning.view.members.iter().skip(1) {
            let _ = owning.server.send(ClientId(member.id.0), Channel::RELIABLE, &w.0);
        }
    }

    /// A member's update; false once it is out of the lobby.
    fn update_member(membership: &mut Membership, now: f64, events: &mut VecDeque<LobbyEvent>) -> bool {
        membership.client.update(now);
        while let Some(message) = membership.client.receive(Channel::RELIABLE) {
            let mut r = Reader(&message);
            match r.u8() {
                Some(STATE) => {
                    let Some(view) = read_view(&mut r) else { continue };
                    match &membership.view {
                        None => events.push_back(LobbyEvent::Joined(membership.lobby)),
                        Some(old) => {
                            for member in &view.members {
                                if old.member(member.id).is_none() {
                                    events.push_back(LobbyEvent::MemberJoined(member.id));
                                }
                            }
                            for member in &old.members {
                                if view.member(member.id).is_none() {
                                    events.push_back(LobbyEvent::MemberLeft(member.id));
                                }
                            }
                        }
                    }
                    events.push_back(LobbyEvent::Changed);
                    membership.view = Some(view);
                }
                Some(CHAT) => {
                    let (Some(from), Some(text)) = (r.u64(), r.text()) else { continue };
                    events.push_back(LobbyEvent::Message { from: MemberId(from), text });
                }
                Some(REFUSED) => {
                    membership.client.disconnect();
                    events.push_back(LobbyEvent::JoinFailed(JoinFailure::Closed));
                    return false;
                }
                Some(KICKED) => membership.kicked = true,
                _ => {}
            }
        }
        let ended = match membership.client.state() {
            ClientState::Connecting | ClientState::Connected => None,
            ClientState::Failed(ConnectFailure::Denied) => Some(LobbyEvent::JoinFailed(JoinFailure::Full)),
            ClientState::Failed(_) => Some(LobbyEvent::JoinFailed(JoinFailure::NotFound)),
            ClientState::Disconnected(_) if membership.view.is_none() => {
                Some(LobbyEvent::JoinFailed(if membership.kicked {
                    JoinFailure::Closed
                } else {
                    JoinFailure::NotFound
                }))
            }
            ClientState::Disconnected(_) if membership.kicked => Some(LobbyEvent::Left(LeftReason::Kicked)),
            ClientState::Disconnected(DisconnectReason::TimedOut) => Some(LobbyEvent::Left(LeftReason::Lost)),
            ClientState::Disconnected(_) => Some(LobbyEvent::Left(LeftReason::Closed)),
        };
        if let Some(ended) = ended {
            events.push_back(ended);
            return false;
        }
        membership.client.flush(now);
        true
    }
}

impl crate::Lobbies for LocalLobbies {
    fn provider(&self) -> Provider {
        Provider::Local
    }

    fn me(&self) -> MemberId {
        self.me
    }

    fn my_name(&self) -> &str {
        &self.name
    }

    fn set_my_name(&mut self, name: &str) -> bool {
        let idle = matches!(self.state, State::Idle);
        if idle {
            self.name = cut_name(name);
        }
        idle
    }

    fn update(&mut self, now: f64) {
        self.now = now;
        self.take_answers();
        self.answer_questions();
        if let Some(search) = &mut self.search {
            if now - search.started >= SEARCH_SECONDS {
                let search = self.search.take().expect("searching");
                let mut found = search.found;
                // Fullest first, as those are the games about to start.
                found.sort_by_key(|lobby| std::cmp::Reverse(lobby.members));
                found.truncate(search.query.most);
                self.events.push_back(LobbyEvent::Found(found));
            } else if now - search.asked >= ASK_AGAIN {
                search.asked = now;
                self.ask(0);
            }
        }
        match &mut self.state {
            State::Idle => {}
            State::Owning(owning) => Self::update_owning(owning, now, &mut self.events),
            State::Looking { lobby, started, asked } => {
                let lobby = *lobby;
                if let Some(address) = self.known.get(&lobby).copied() {
                    self.connect(lobby, address);
                } else if now - *started >= LOOK_SECONDS {
                    self.state = State::Idle;
                    self.events.push_back(LobbyEvent::JoinFailed(JoinFailure::NotFound));
                } else if now - *asked >= ASK_AGAIN {
                    *asked = now;
                    self.ask(lobby.0);
                }
            }
            State::Member(membership) => {
                if !Self::update_member(membership, now, &mut self.events) {
                    self.state = State::Idle;
                }
            }
        }
    }

    fn create(&mut self, options: LobbyOptions) -> Result<(), LobbyError> {
        if !matches!(self.state, State::Idle) {
            return Err(LobbyError::Busy);
        }
        let mut data = std::collections::BTreeMap::new();
        for (key, value) in &options.data {
            check_entry(&data, key, value, MAX_LOBBY_DATA)?;
            apply_entry(&mut data, key, value);
        }
        let link = (self.open_link)().map_err(|error| {
            tracing::warn!("making a lobby: {error}");
            LobbyError::Unavailable
        })?;
        if let Err(error) = self.discovery.listen(true) {
            // It can still be joined by its code from this machine's address; it just can't be found.
            tracing::warn!("a lobby on the local network can't be found by others: {error}");
        }
        let max_members = options.max_members.max(1);
        let config = ServerConfig {
            protocol_id: self.protocol(),
            private_key: self.key,
            max_clients: usize::from(max_members - 1).max(1),
            public_addresses: Vec::new(),
            connection: ConnectionConfig::default(),
        };
        // Codes stay eight letters long.
        let id = LobbyId((random_u64() & 0xff_ffff_ffff).max(1));
        let me = Member { id: self.me, name: self.name.clone(), data: Default::default() };
        let view =
            LobbyView { id, kind: options.kind, owner: self.me, max_members, joinable: true, data, members: vec![me] };
        let server = Server::new(config, link, self.now);
        self.state = State::Owning(Box::new(Owning { server, view, putting_out: Vec::new(), changed: false }));
        self.events.push_back(LobbyEvent::Created(id));
        self.events.push_back(LobbyEvent::Changed);
        Ok(())
    }

    fn find(&mut self, query: LobbyQuery) {
        self.search = Some(Search { query, started: self.now, asked: self.now, found: Vec::new() });
        self.ask(0);
    }

    fn join(&mut self, lobby: LobbyId) -> Result<(), LobbyError> {
        if !matches!(self.state, State::Idle) {
            return Err(LobbyError::Busy);
        }
        match self.known.get(&lobby).copied() {
            Some(address) => self.connect(lobby, address),
            None => {
                self.state = State::Looking { lobby, started: self.now, asked: self.now };
                self.ask(lobby.0);
            }
        }
        Ok(())
    }

    fn leave(&mut self) {
        match std::mem::replace(&mut self.state, State::Idle) {
            State::Owning(mut owning) => {
                owning.server.shut_down();
                // What says so goes now, before the server is gone.
                owning.server.flush(self.now);
                let _ = self.discovery.listen(false);
                self.events.push_back(LobbyEvent::Left(LeftReason::Left));
            }
            State::Member(mut membership) => {
                membership.client.disconnect();
                if membership.view.is_some() {
                    self.events.push_back(LobbyEvent::Left(LeftReason::Left));
                }
            }
            State::Idle | State::Looking { .. } => {}
        }
    }

    fn lobby(&self) -> Option<&LobbyView> {
        match &self.state {
            State::Owning(owning) => Some(&owning.view),
            State::Member(membership) => membership.view.as_ref(),
            _ => None,
        }
    }

    fn is_busy(&self) -> bool {
        matches!(&self.state, State::Looking { .. }) || matches!(&self.state, State::Member(m) if m.view.is_none())
    }

    fn set_data(&mut self, key: &str, value: &str) -> Result<(), LobbyError> {
        let owning = self.owning()?;
        check_entry(&owning.view.data, key, value, MAX_LOBBY_DATA)?;
        apply_entry(&mut owning.view.data, key, value);
        owning.changed = true;
        Ok(())
    }

    fn set_member_data(&mut self, key: &str, value: &str) -> Result<(), LobbyError> {
        match &mut self.state {
            State::Owning(owning) => {
                let me = &mut owning.view.members[0];
                check_entry(&me.data, key, value, MAX_MEMBER_DATA)?;
                apply_entry(&mut me.data, key, value);
                owning.changed = true;
                Ok(())
            }
            State::Member(membership) => {
                let me = self.me;
                let mine = membership.view.as_ref().and_then(|view| view.member(me)).ok_or(LobbyError::NotInLobby)?;
                check_entry(&mine.data, key, value, MAX_MEMBER_DATA)?;
                let mut w = Writer::default();
                w.u8(MEMBER_DATA).text(key).text(value);
                let _ = membership.client.send(Channel::RELIABLE, &w.0);
                Ok(())
            }
            _ => Err(LobbyError::NotInLobby),
        }
    }

    fn set_joinable(&mut self, joinable: bool) -> Result<(), LobbyError> {
        let owning = self.owning()?;
        owning.view.joinable = joinable;
        owning.changed = true;
        Ok(())
    }

    fn send_message(&mut self, text: &str) -> Result<(), LobbyError> {
        if text.len() > MAX_MESSAGE {
            return Err(LobbyError::TooLong);
        }
        let me = self.me;
        match &mut self.state {
            State::Owning(owning) => {
                Self::chat(owning, me, text, &mut self.events);
                Ok(())
            }
            State::Member(membership) if membership.view.is_some() => {
                let mut w = Writer::default();
                w.u8(SAY).text(text);
                let _ = membership.client.send(Channel::RELIABLE, &w.0);
                Ok(())
            }
            _ => Err(LobbyError::NotInLobby),
        }
    }

    fn kick(&mut self, member: MemberId) -> Result<(), LobbyError> {
        let now = self.now;
        let owning = self.owning()?;
        if member == owning.view.owner || owning.view.member(member).is_none() {
            return Ok(());
        }
        let client = ClientId(member.0);
        let _ = owning.server.send(client, Channel::RELIABLE, &[KICKED]);
        owning.putting_out.push((client, now + PUT_OUT_AFTER));
        Ok(())
    }

    fn take_event(&mut self) -> Option<LobbyEvent> {
        self.events.pop_front()
    }

    fn game_address(&self, port: u16) -> Option<SocketAddr> {
        match &self.state {
            State::Owning(_) => Some(SocketAddr::from((Ipv4Addr::LOCALHOST, port))),
            State::Member(membership) if membership.view.is_some() => {
                Some(SocketAddr::new(membership.client.server().ip(), port))
            }
            _ => None,
        }
    }
}

/// Dropped, a lobby's owner ends it and a member leaves it, telling the others.
impl Drop for LocalLobbies {
    fn drop(&mut self) {
        crate::Lobbies::leave(self);
    }
}

impl LocalLobbies {
    fn owning(&mut self) -> Result<&mut Owning, LobbyError> {
        match &mut self.state {
            State::Owning(owning) => Ok(owning),
            State::Member(_) => Err(LobbyError::NotOwner),
            _ => Err(LobbyError::NotInLobby),
        }
    }
}

fn write_view(w: &mut Writer, view: &LobbyView) {
    let kind = match view.kind {
        LobbyKind::Public => 0,
        LobbyKind::FriendsOnly => 1,
        LobbyKind::Private => 2,
    };
    w.u64(view.id.0).u8(kind).u64(view.owner.0).u16(view.max_members).u8(u8::from(view.joinable)).map(&view.data);
    w.u16(view.members.len() as u16);
    for member in &view.members {
        w.u64(member.id.0).text(&member.name).map(&member.data);
    }
}

fn read_view(r: &mut Reader) -> Option<LobbyView> {
    let id = LobbyId(r.u64()?);
    let kind = match r.u8()? {
        0 => LobbyKind::Public,
        1 => LobbyKind::FriendsOnly,
        _ => LobbyKind::Private,
    };
    let owner = MemberId(r.u64()?);
    let max_members = r.u16()?;
    let joinable = r.u8()? != 0;
    let data = r.map()?;
    let count = r.u16()?;
    let mut members = Vec::with_capacity(count as usize);
    for _ in 0..count {
        members.push(Member { id: MemberId(r.u64()?), name: r.text()?, data: r.map()? });
    }
    Some(LobbyView { id, kind, owner, max_members, joinable, data, members })
}

fn random_u64() -> u64 {
    u64::from_le_bytes(voxear_net::random_key()[..8].try_into().expect("8 bytes"))
}

/// The protocol lobbies are held over, apart from the game's own, so a game
/// client never reaches a lobby nor a lobby's member a game.
fn lobby_protocol(protocol_id: u64) -> u64 {
    protocol_id ^ 0x6c6f_6262_7920_0001
}

/// The key lobbies of a game are joined with: every copy of the game works
/// it out the same, as with joining a game by its address.
fn lobby_key(protocol_id: u64) -> Key {
    let mut key = [0u8; 32];
    for (i, chunk) in key.chunks_mut(8).enumerate() {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for byte in protocol_id.to_le_bytes().iter().chain([i as u8].iter()).chain(b"voxear lobby key".iter()) {
            hash = (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3);
        }
        chunk.copy_from_slice(&hash.to_le_bytes());
    }
    key
}
