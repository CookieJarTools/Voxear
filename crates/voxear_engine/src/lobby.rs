//! Lobbies in a running game: where players gather before they play,
//! made, found and joined through the project's platform (see
//! `voxear_platform`), and handed over to networked play.
//!
//! The hand-over: the lobby's owner calls [`LobbyCall::StartGame`], which
//! hosts the game (see `net::serve`) and writes its port into the lobby's
//! data under [`GAME_PORT_KEY`]. Every member's game sees it and joins the
//! owner's as any client joins a server, and so does a member joining
//! later. From there it is networked play as ever: the level, its edits and
//! the rest come as they do to any player joining. Leaving the lobby does
//! not end the game, nor the game the lobby.
//!
//! On Steam the game is played over Steam's relay: the owner hosts it there,
//! and members reach it by the owner's Steam ID (see
//! `voxear_platform::steam`). An invitation accepted in Steam, while the
//! game runs or by starting it (`+connect_lobby`), joins the lobby and so
//! its game.
//!
//! C# (`Lobby`, `Lobbies`) and the editor's `lobby.*` calls both come
//! through [`call`], given and answering JSON.

use std::collections::{BTreeMap, VecDeque};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use voxear_ecs::World;
use voxear_platform::{
    Distance, Filter, JoinFailure, LeftReason, Lobbies, LobbyError, LobbyEvent, LobbyId, LobbyInfo, LobbyKind,
    LobbyOptions, LobbyQuery, LobbyView, LocalLobbies, MemberId, Provider, SteamLobbies,
};

use crate::net::{NetDefaults, NetRole, NetSession};

/// The lobby's data the owner's game port is kept under, once it started.
pub const GAME_PORT_KEY: &str = "voxear.game";
/// The most events kept for scripts that never take them.
const MOST_EVENTS: usize = 256;
/// The most kept for `lobby.events`.
const MOST_RECENT: usize = 64;

/// `[platform]` in `voxear.toml`.
///
/// ```toml
/// [platform]
/// provider = "auto"     # auto, steam or local
/// lan_port = 47777
/// steam_app_id = 480    # Steam's shared test game, until the game has its own
/// ```
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PlatformSettings {
    /// Whose lobbies the game uses.
    pub provider: PlatformProvider,
    /// The port lobbies on the local network are asked for on.
    pub lan_port: u16,
    /// The game's Steam App ID: 480, Steam's shared test game, until the
    /// game has its own. Development runs write it to `steam_appid.txt`,
    /// as Steam reads it there for a game it did not start.
    pub steam_app_id: u32,
    /// A released game's: Steam starts it, and no `steam_appid.txt` is
    /// written. Set by the player of a build that is not a development one.
    #[serde(skip)]
    pub released: bool,
}

impl Default for PlatformSettings {
    fn default() -> Self {
        Self {
            provider: PlatformProvider::Auto,
            lan_port: voxear_platform::DISCOVERY_PORT,
            steam_app_id: 480,
            released: false,
        }
    }
}

/// Whose lobbies a game uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformProvider {
    /// Steam's, where the developer's Steamworks library is there and Steam
    /// runs for the game; else the local network's.
    #[default]
    Auto,
    /// Steam's alone: lobbies can't be opened without Steam.
    Steam,
    /// The local network's, even with Steam running.
    Local,
}

/// Starts Steam for the game, once, where the developer's Steamworks
/// library is there; for a development run with Steam's lobbies, first
/// writes the App ID where Steam reads it.
pub fn open_steam(settings: &PlatformSettings) {
    let app_id = (settings.provider != PlatformProvider::Local && !settings.released).then_some(settings.steam_app_id);
    voxear_platform::steam::open(app_id);
}

/// The lobbies `settings` choose, for the game `protocol_id` names: Steam's
/// where chosen and running, else the local network's.
pub fn open_provider(settings: &PlatformSettings, protocol_id: u64, name: &str) -> Result<Box<dyn Lobbies>> {
    open_steam(settings);
    let steam = || SteamLobbies::new(protocol_id).map(|lobbies| Box::new(lobbies) as Box<dyn Lobbies>);
    let local = || -> Result<Box<dyn Lobbies>> {
        let lobbies = LocalLobbies::on_network(protocol_id, name, settings.lan_port)
            .context("opening lobbies on the local network")?;
        Ok(Box::new(lobbies))
    };
    match settings.provider {
        PlatformProvider::Local => local(),
        PlatformProvider::Auto => steam().map_or_else(local, Ok),
        PlatformProvider::Steam => steam().with_context(|| match voxear_platform::steam::library_path() {
            None => "the project's lobbies are Steam's, but there is no Steamworks library beside the game \
                     (or named by VOXEAR_STEAMWORKS)"
                .to_string(),
            Some(path) => format!("the project's lobbies are Steam's, but Steam is not running for the game ({})", path.display()),
        }),
    }
}

/// The game's lobbies, opened the first time a lobby is asked for.
pub struct LobbyHub {
    lobbies: Box<dyn Lobbies>,
    now: f64,
    /// For scripts, taken by them.
    events: VecDeque<Value>,
    /// The last few, for `lobby.events`.
    recent: VecDeque<Value>,
    found: Vec<LobbyInfo>,
    searching: bool,
    /// The lobby and game port this game last joined the game of, so it
    /// joins once.
    joined_game: Option<(LobbyId, String)>,
    /// Starts the game as soon as the lobby it asked for is made.
    start_when_made: bool,
}

/// A lobby to start with, as the command line's `--lobby` asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LobbyStart {
    /// Make a lobby and host its game at once, for others to join by its code.
    Create,
    /// Join the lobby a code names, and its game.
    Join(LobbyId),
}

impl LobbyStart {
    /// `create`, or a lobby's code.
    pub fn parse(text: &str) -> Result<Self> {
        match text.trim() {
            "create" => Ok(Self::Create),
            code => LobbyId::from_code(code)
                .map(Self::Join)
                .with_context(|| format!("--lobby takes `create` or a lobby's code, not {code}")),
        }
    }

    /// The lobby Steam names by its Steam ID, as it starts a game with
    /// `+connect_lobby` for an invitation accepted.
    pub fn steam_lobby(text: &str) -> Result<Self> {
        let id = text.trim().parse().with_context(|| format!("+connect_lobby {text} is not a lobby's Steam ID"))?;
        Ok(Self::Join(LobbyId(id)))
    }
}

/// Makes or joins a lobby as the game starts.
pub fn begin(world: &mut World, start: LobbyStart) -> Result<()> {
    match start {
        LobbyStart::Create => {
            let most = world.resource::<NetDefaults>().map_or(4, |defaults| defaults.0.max_players).clamp(1, 250);
            call(world, LobbyCall::Create, &json!({ "kind": "friends_only", "max_members": most }))?;
            world.resource_mut::<LobbyHub>().expect("opened").start_when_made = true;
        }
        LobbyStart::Join(lobby) => drop(call(world, LobbyCall::Join, &json!({ "lobby": lobby.0.to_string() }))?),
    }
    Ok(())
}

/// What [`call`] does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LobbyCall {
    State,
    Create,
    Find,
    Join,
    Leave,
    SetData,
    SetMemberData,
    SetJoinable,
    Say,
    Kick,
    StartGame,
    TakeEvents,
    SetName,
    Events,
    Invite,
}

impl LobbyCall {
    /// By its number, as `NativeLobby` in Voxear.Networking numbers them.
    pub const ALL: [LobbyCall; 15] = [
        Self::State,
        Self::Create,
        Self::Find,
        Self::Join,
        Self::Leave,
        Self::SetData,
        Self::SetMemberData,
        Self::SetJoinable,
        Self::Say,
        Self::Kick,
        Self::StartGame,
        Self::TakeEvents,
        Self::SetName,
        Self::Events,
        Self::Invite,
    ];

    /// By its name in `lobby.*` calls, such as `set_data`.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|call| call.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::State => "state",
            Self::Create => "create",
            Self::Find => "find",
            Self::Join => "join",
            Self::Leave => "leave",
            Self::SetData => "set_data",
            Self::SetMemberData => "set_member_data",
            Self::SetJoinable => "set_joinable",
            Self::Say => "say",
            Self::Kick => "kick",
            Self::StartGame => "start_game",
            Self::TakeEvents => "take_events",
            Self::SetName => "set_name",
            Self::Events => "events",
            Self::Invite => "invite",
        }
    }
}

/// Sets what answers `Lobby` in scripts.
pub(crate) fn register() {
    voxear_scripting::set_lobby_call(|world, what, text| {
        let call = usize::try_from(what).ok().and_then(|n| LobbyCall::ALL.get(n)).context("no such lobby call")?;
        let args: Value = if text.trim().is_empty() { json!({}) } else { serde_json::from_str(text)? };
        Ok(self::call(world, *call, &args)?.to_string())
    });
}

/// The player's name on the local network until the game names them: the
/// system's user.
fn system_name() -> String {
    ["USER", "USERNAME"].iter().find_map(|name| std::env::var(name).ok()).unwrap_or_else(|| "Player".to_string())
}

/// Opens the game's lobbies, if they are not open.
fn open(world: &mut World) -> Result<()> {
    if world.resource::<LobbyHub>().is_some() {
        return Ok(());
    }
    anyhow::ensure!(
        crate::modules::has(world, crate::modules::Module::Networking),
        "lobbies need the Networking module; switch it on in Project Settings"
    );
    let Some(NetDefaults(settings)) = world.resource::<NetDefaults>().cloned() else {
        bail!("lobbies need the game running");
    };
    let platform = world.resource::<PlatformSettings>().cloned().unwrap_or_default();
    let lobbies = open_provider(&platform, settings.protocol_id, &system_name())?;
    world.insert_resource(LobbyHub {
        lobbies,
        now: 0.0,
        events: VecDeque::new(),
        recent: VecDeque::new(),
        found: Vec::new(),
        searching: false,
        joined_game: None,
        start_when_made: false,
    });
    Ok(())
}

/// Opens lobbies over `lobbies` in place of the network's, as tests do.
pub fn open_with(world: &mut World, lobbies: Box<dyn Lobbies>) {
    world.insert_resource(LobbyHub {
        lobbies,
        now: 0.0,
        events: VecDeque::new(),
        recent: VecDeque::new(),
        found: Vec::new(),
        searching: false,
        joined_game: None,
        start_when_made: false,
    });
}

/// Once a frame, `delta` seconds long, before networked play takes in what
/// came: what happened in the lobby, and a member joining the game its
/// owner started.
pub fn update(world: &mut World, delta: f32) {
    open_for_steam(world);
    let Some(mut hub) = world.remove_resource::<LobbyHub>() else { return };
    hub.now += f64::from(delta);
    let now = hub.now;
    hub.lobbies.update(now);
    let mut start = false;
    while let Some(event) = hub.lobbies.take_event() {
        match &event {
            LobbyEvent::Found(found) => {
                hub.found = found.clone();
                hub.searching = false;
            }
            LobbyEvent::Created(id) => {
                tracing::info!("made lobby {}: others join it by its code", id.code());
                start = std::mem::take(&mut hub.start_when_made);
            }
            LobbyEvent::Joined(id) => tracing::info!("joined lobby {}", id.code()),
            _ => {}
        }
        hub.tell(event_json(&event));
    }
    join_started_game(world, &mut hub);
    world.insert_resource(hub);
    if start && let Err(error) = start_game(world) {
        tracing::error!("starting the lobby's game: {error:#}");
    }
}

/// With Steam running for the game, its lobbies are open from the start,
/// so that an invitation accepted in Steam joins with no code of the game's.
fn open_for_steam(world: &mut World) {
    if world.resource::<LobbyHub>().is_some() || voxear_platform::steam::get().is_none() {
        return;
    }
    let provider = world.resource::<PlatformSettings>().map_or(PlatformProvider::Auto, |platform| platform.provider);
    let ready = world.resource::<NetDefaults>().is_some()
        && crate::modules::has(world, crate::modules::Module::Networking)
        && provider != PlatformProvider::Local;
    if ready && let Err(error) = open(world) {
        tracing::warn!("opening Steam's lobbies: {error:#}");
    }
}

impl LobbyHub {
    fn tell(&mut self, event: Value) {
        self.recent.push_back(event.clone());
        self.events.push_back(event);
        while self.events.len() > MOST_EVENTS {
            self.events.pop_front();
        }
        while self.recent.len() > MOST_RECENT {
            self.recent.pop_front();
        }
    }

    pub fn lobbies(&self) -> &dyn Lobbies {
        &*self.lobbies
    }
}

/// A member's game joins the game the lobby's owner started, once.
fn join_started_game(world: &mut World, hub: &mut LobbyHub) {
    let me = hub.lobbies.me();
    let Some(view) = hub.lobbies.lobby() else { return };
    let Some(port) = view.data.get(GAME_PORT_KEY).cloned() else { return };
    let this = Some((view.id, port.clone()));
    if view.owner == me || hub.joined_game == this || world.resource::<NetSession>().is_some() {
        return;
    }
    hub.joined_game = this;
    let address = port.parse::<u16>().ok().and_then(|port| hub.lobbies.game_address(port));
    let (Some(address), Some(NetDefaults(settings))) = (address, world.resource::<NetDefaults>().cloned()) else {
        tracing::warn!("the lobby's game can't be joined: its port reads {port}");
        return;
    };
    let joined = match hub.lobbies.transport() {
        Some(transport) => crate::net::connect_on(world, settings, address, transport),
        None => crate::net::connect(world, settings, address),
    };
    match joined {
        Ok(()) => hub.tell(json!({ "kind": "game_started", "address": address.to_string() })),
        Err(error) => tracing::error!("joining the lobby's game: {error:#}"),
    }
}

/// Does what `what` asks with `args`, as C# and the editor's `lobby.*`
/// calls ask, and answers in JSON.
pub fn call(world: &mut World, what: LobbyCall, args: &Value) -> Result<Value> {
    if what == LobbyCall::State && world.resource::<LobbyHub>().is_none() {
        return Ok(json!({ "open": false, "lobby": null }));
    }
    if matches!(what, LobbyCall::TakeEvents | LobbyCall::Events) && world.resource::<LobbyHub>().is_none() {
        return Ok(json!([]));
    }
    open(world)?;
    if what == LobbyCall::StartGame {
        return start_game(world);
    }
    let hub = world.resource_mut::<LobbyHub>().expect("opened");
    let text = |name: &str| args.get(name).and_then(Value::as_str).unwrap_or_default().to_string();
    let refused = |error: voxear_platform::LobbyError| anyhow::anyhow!("{error}");
    match what {
        LobbyCall::State => return Ok(state_json(hub)),
        LobbyCall::Create => {
            let kind = match args.get("kind").and_then(Value::as_str).unwrap_or("friends_only") {
                "public" => LobbyKind::Public,
                "friends_only" => LobbyKind::FriendsOnly,
                "private" => LobbyKind::Private,
                other => bail!("a lobby's kind is public, friends_only or private, not {other}"),
            };
            let max_members = args.get("max_members").and_then(Value::as_u64).unwrap_or(4).clamp(1, 250) as u16;
            let data = text_map(args.get("data"));
            hub.lobbies.create(LobbyOptions { kind, max_members, data }).map_err(refused)?;
        }
        LobbyCall::Find => {
            let query = query(args)?;
            hub.searching = true;
            hub.lobbies.find(query);
        }
        LobbyCall::Join => {
            let lobby = match (args.get("lobby"), args.get("code").and_then(Value::as_str)) {
                (Some(id), _) => LobbyId(id_of(id).context("`lobby` is a lobby's id")?),
                (None, Some(code)) => {
                    LobbyId::from_code(code).with_context(|| format!("{code} is not a lobby's code"))?
                }
                (None, None) => bail!("join a lobby by its `lobby` id or its `code`"),
            };
            hub.lobbies.join(lobby).map_err(refused)?;
        }
        LobbyCall::Leave => hub.lobbies.leave(),
        LobbyCall::SetData => hub.lobbies.set_data(&text("key"), &text("value")).map_err(refused)?,
        LobbyCall::SetMemberData => hub.lobbies.set_member_data(&text("key"), &text("value")).map_err(refused)?,
        LobbyCall::SetJoinable => {
            let joinable = args.get("joinable").and_then(Value::as_bool).unwrap_or(true);
            hub.lobbies.set_joinable(joinable).map_err(refused)?;
        }
        LobbyCall::Say => hub.lobbies.send_message(&text("text")).map_err(refused)?,
        LobbyCall::Kick => {
            let member = args.get("member").and_then(id_of).context("`member` is a member's id")?;
            hub.lobbies.kick(MemberId(member)).map_err(refused)?;
        }
        LobbyCall::SetName => {
            if !hub.lobbies.set_my_name(&text("name")) {
                bail!("the player's name can't be changed in a lobby, nor where the platform names them");
            }
        }
        LobbyCall::Invite => {
            let invited = match hub.lobbies.invite() {
                Ok(()) => true,
                Err(LobbyError::Unavailable) => false,
                Err(error) => return Err(refused(error)),
            };
            let mut state = state_json(hub);
            state["invited"] = json!(invited);
            return Ok(state);
        }
        LobbyCall::TakeEvents => return Ok(Value::Array(hub.events.drain(..).collect())),
        LobbyCall::Events => return Ok(Value::Array(hub.recent.iter().cloned().collect())),
        LobbyCall::StartGame => unreachable!("answered above"),
    }
    Ok(state_json(world.resource::<LobbyHub>().expect("opened")))
}

/// The owner hosts the game, on the project's port or, where that is taken,
/// on any, and tells the lobby where.
fn start_game(world: &mut World) -> Result<Value> {
    let hub = world.resource::<LobbyHub>().expect("opened");
    let view = hub.lobbies.lobby().context("not in a lobby")?;
    anyhow::ensure!(view.owner == hub.lobbies.me(), "only the lobby's owner starts its game");
    let Some(NetDefaults(settings)) = world.resource::<NetDefaults>().cloned() else {
        bail!("the game is not running")
    };
    let relay = hub.lobbies.transport();
    let port = match world.resource::<NetSession>() {
        Some(session) if session.role() == NetRole::Host => {
            let on_relay = voxear_platform::steam::steam_id_of(session.address()).is_some();
            if relay.is_some() && !on_relay {
                bail!("this game hosts over UDP, which Steam's players can't reach; Net.Disconnect() first, and the lobby hosts it over Steam's relay");
            }
            session.address().port()
        }
        Some(_) => bail!("this game is already in a networked game it does not host; Net.Disconnect() first"),
        None => match relay {
            Some(relay) => crate::net::serve_on(world, settings, relay, true)?.port(),
            None => crate::net::serve(world, settings.clone(), settings.port, true)
                .or_else(|_| crate::net::serve(world, settings, 0, true))?
                .port(),
        },
    };
    let hub = world.resource_mut::<LobbyHub>().expect("opened");
    hub.lobbies.set_data(GAME_PORT_KEY, &port.to_string()).map_err(|error| anyhow::anyhow!("{error}"))?;
    hub.tell(json!({ "kind": "game_started", "address": format!("0.0.0.0:{port}") }));
    Ok(state_json(hub))
}

fn query(args: &Value) -> Result<LobbyQuery> {
    let mut query = LobbyQuery::default();
    for filter in args.get("filters").and_then(Value::as_array).into_iter().flatten() {
        let key = filter.get("key").and_then(Value::as_str).context("a filter names its `key`")?.to_string();
        let value = filter.get("value").context("a filter has a `value`")?;
        let text = value.as_str().map(str::to_string).unwrap_or_else(|| value.to_string());
        let number = || value.as_i64().or_else(|| value.as_str().and_then(|v| v.parse().ok()));
        query.filters.push(match filter.get("is").and_then(Value::as_str).unwrap_or("equals") {
            "equals" => Filter::Equals(key, text),
            "not_equals" => Filter::NotEquals(key, text),
            "below" => Filter::Below(key, number().context("`below` compares a whole number")?),
            "above" => Filter::Above(key, number().context("`above` compares a whole number")?),
            other => bail!("a filter `is` equals, not_equals, below or above, not {other}"),
        });
    }
    if let Some(free) = args.get("free").and_then(Value::as_u64) {
        query.free = free.min(250) as u16;
    }
    if let Some(most) = args.get("most").and_then(Value::as_u64) {
        query.most = most.clamp(1, 500) as usize;
    }
    query.distance = match args.get("distance").and_then(Value::as_str).unwrap_or("default") {
        "near" => Distance::Near,
        "far" => Distance::Far,
        "worldwide" => Distance::Worldwide,
        _ => Distance::Default,
    };
    Ok(query)
}

/// An id given as text (as this module writes them, since JSON's numbers
/// can't hold every 64-bit one) or as a number.
fn id_of(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
}

fn text_map(value: Option<&Value>) -> BTreeMap<String, String> {
    let Some(Value::Object(map)) = value else { return BTreeMap::new() };
    map.iter()
        .map(|(key, value)| (key.clone(), value.as_str().map(str::to_string).unwrap_or_else(|| value.to_string())))
        .collect()
}

fn kind_name(kind: LobbyKind) -> &'static str {
    match kind {
        LobbyKind::Public => "public",
        LobbyKind::FriendsOnly => "friends_only",
        LobbyKind::Private => "private",
    }
}

fn view_json(view: &LobbyView, me: MemberId) -> Value {
    let members: Vec<Value> = view
        .members
        .iter()
        .map(|member| {
            json!({
                "id": member.id.0.to_string(),
                "name": member.name,
                "data": member.data,
                "owner": member.id == view.owner,
                "me": member.id == me,
            })
        })
        .collect();
    json!({
        "id": view.id.0.to_string(),
        "code": view.id.code(),
        "kind": kind_name(view.kind),
        "owner": view.owner.0.to_string(),
        "max_members": view.max_members,
        "joinable": view.joinable,
        "data": view.data,
        "members": members,
        "game_started": view.data.contains_key(GAME_PORT_KEY),
    })
}

fn info_json(info: &LobbyInfo) -> Value {
    json!({
        "id": info.id.0.to_string(),
        "code": info.id.code(),
        "owner_name": info.owner_name,
        "members": info.members,
        "max_members": info.max_members,
        "data": info.data,
    })
}

fn state_json(hub: &LobbyHub) -> Value {
    let me = hub.lobbies.me();
    json!({
        "open": true,
        "provider": match hub.lobbies.provider() {
            Provider::Local => "local",
            Provider::Steam => "steam",
        },
        "me": me.0.to_string(),
        "name": hub.lobbies.my_name(),
        "busy": hub.lobbies.is_busy(),
        "searching": hub.searching,
        "lobby": hub.lobbies.lobby().map(|view| view_json(view, me)),
        "found": hub.found.iter().map(info_json).collect::<Vec<_>>(),
    })
}

fn event_json(event: &LobbyEvent) -> Value {
    let failure = |failure: &JoinFailure| match failure {
        JoinFailure::NotFound => "not_found",
        JoinFailure::Full => "full",
        JoinFailure::Closed => "closed",
        JoinFailure::OtherGame => "other_game",
    };
    let left = |reason: &LeftReason| match reason {
        LeftReason::Left => "left",
        LeftReason::Kicked => "kicked",
        LeftReason::Closed => "closed",
        LeftReason::Lost => "lost",
    };
    match event {
        LobbyEvent::Created(id) => json!({ "kind": "created", "lobby": id.0.to_string() }),
        LobbyEvent::Joined(id) => json!({ "kind": "joined", "lobby": id.0.to_string() }),
        LobbyEvent::JoinFailed(why) => json!({ "kind": "join_failed", "reason": failure(why) }),
        LobbyEvent::Found(found) => {
            json!({ "kind": "found", "lobbies": found.iter().map(info_json).collect::<Vec<_>>() })
        }
        LobbyEvent::Changed => json!({ "kind": "changed" }),
        LobbyEvent::MemberJoined(id) => json!({ "kind": "member_joined", "member": id.0.to_string() }),
        LobbyEvent::MemberLeft(id) => json!({ "kind": "member_left", "member": id.0.to_string() }),
        LobbyEvent::Message { from, text } => json!({ "kind": "message", "member": from.0.to_string(), "text": text }),
        LobbyEvent::Left(why) => json!({ "kind": "left", "reason": left(why) }),
    }
}
