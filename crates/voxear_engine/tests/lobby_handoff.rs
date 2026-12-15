//! A lobby handed over to networked play, on this machine's own network:
//! one game makes a lobby and starts its game, another finds the lobby,
//! joins it and so joins the game, as `Lobby.QuickJoin` does.

use serde_json::{Value, json};
use voxear_ecs::World;
use voxear_engine::lobby::{self, LobbyCall};
use voxear_engine::net::{self, NetDefaults, NetRole, NetSession, NetSettings, NetworkSettings};
use voxear_platform::LocalLobbies;

const TICK: f32 = 1.0 / 60.0;

fn game(name: &str, lan_port: u16) -> World {
    let mut world = World::new();
    let settings =
        NetSettings { port: 0, ..NetSettings::for_project("Lobby test", "1.0", &NetworkSettings::default()) };
    let lobbies = LocalLobbies::on_network(settings.protocol_id, name, lan_port).expect("sockets to test with");
    world.insert_resource(NetDefaults(settings));
    lobby::open_with(&mut world, Box::new(lobbies));
    world
}

/// Frames of every game, `seconds` long all told, a little real time apart
/// so packets over the machine's network arrive.
fn run(games: &mut [&mut World], seconds: f32) {
    for _ in 0..(seconds / TICK) as usize {
        for world in games.iter_mut() {
            lobby::update(world, TICK);
            net::frame_begin(world, TICK, &[]);
            net::fixed_tick(world);
            net::frame_end(world);
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

fn kinds(events: &Value) -> Vec<String> {
    events.as_array().unwrap().iter().map(|event| event["kind"].as_str().unwrap().to_string()).collect()
}

#[test]
fn a_member_joins_the_game_its_lobbys_owner_started() {
    let lan_port = 46000 + (std::process::id() % 900) as u16;
    let (mut owner, mut member) = (game("Ada", lan_port), game("Grace", lan_port));

    let made =
        lobby::call(&mut owner, LobbyCall::Create, &json!({ "kind": "public", "data": { "mode": "coop" } })).unwrap();
    assert_eq!(made["lobby"]["members"][0]["name"], "Ada");
    let found =
        lobby::call(&mut member, LobbyCall::Find, &json!({ "filters": [{ "key": "mode", "value": "coop" }] })).unwrap();
    assert_eq!(found["searching"], true);
    run(&mut [&mut owner, &mut member], 1.0);
    let state = lobby::call(&mut member, LobbyCall::State, &json!({})).unwrap();
    let id = made["lobby"]["id"].clone();
    assert!(state["found"].as_array().unwrap().iter().any(|lobby| lobby["id"] == id), "found: {state}");

    lobby::call(&mut member, LobbyCall::Join, &json!({ "lobby": id })).unwrap();
    run(&mut [&mut owner, &mut member], 1.0);
    assert!(
        lobby::call(&mut member, LobbyCall::StartGame, &json!({})).is_err(),
        "only the owner starts the lobby's game"
    );
    assert!(member.resource::<NetSession>().is_none(), "nothing joined before the game starts");

    let started = lobby::call(&mut owner, LobbyCall::StartGame, &json!({})).unwrap();
    assert_eq!(started["lobby"]["game_started"], true);
    assert_eq!(owner.resource::<NetSession>().map(NetSession::role), Some(NetRole::Host));
    run(&mut [&mut owner, &mut member], 2.0);

    let session = member.resource::<NetSession>().expect("the member joined the game");
    assert_eq!(session.role(), NetRole::Client);
    assert!(session.is_connected(), "connected to the owner's game");
    assert_eq!(owner.resource::<NetSession>().unwrap().players().len(), 2, "the host and the member play");

    let heard = lobby::call(&mut member, LobbyCall::TakeEvents, &json!({})).unwrap();
    let heard = kinds(&heard);
    for kind in ["found", "joined", "changed", "game_started"] {
        assert!(heard.contains(&kind.to_string()), "{kind} in {heard:?}");
    }
    let owner_heard = kinds(&lobby::call(&mut owner, LobbyCall::TakeEvents, &json!({})).unwrap());
    for kind in ["created", "member_joined", "game_started"] {
        assert!(owner_heard.contains(&kind.to_string()), "{kind} in {owner_heard:?}");
    }
    assert_eq!(kinds(&lobby::call(&mut member, LobbyCall::TakeEvents, &json!({})).unwrap()).len(), 0, "taken once");
    assert!(
        !kinds(&lobby::call(&mut member, LobbyCall::Events, &json!({})).unwrap()).is_empty(),
        "the last few kept for vox"
    );

    // Leaving the lobby does not end the game.
    lobby::call(&mut owner, LobbyCall::Leave, &json!({})).unwrap();
    run(&mut [&mut owner, &mut member], 0.5);
    let state = lobby::call(&mut member, LobbyCall::State, &json!({})).unwrap();
    assert!(state["lobby"].is_null(), "the lobby ended with its owner");
    assert!(member.resource::<NetSession>().is_some_and(NetSession::is_connected), "the game goes on");
}

#[test]
fn without_steam_lobbies_are_the_local_networks() {
    if voxear_platform::steam::library_path().is_some() {
        // A Steamworks library is named here: Steam may run, and Auto would choose it.
        return;
    }
    let lan_port = 47000 + (std::process::id() % 900) as u16;
    let auto = lobby::PlatformSettings { lan_port, ..Default::default() };
    assert_eq!(auto.provider, lobby::PlatformProvider::Auto);
    let opened = lobby::open_provider(&auto, 7, "Ada").expect("the local network's");
    assert_eq!(opened.provider(), voxear_platform::Provider::Local);

    let steam_only = lobby::PlatformSettings { provider: lobby::PlatformProvider::Steam, ..auto.clone() };
    let refused = lobby::open_provider(&steam_only, 7, "Ada").err().expect("no Steam here");
    assert!(format!("{refused:#}").contains("no Steamworks library"), "{refused:#}");

    let local = lobby::PlatformSettings { provider: lobby::PlatformProvider::Local, ..auto };
    assert_eq!(lobby::open_provider(&local, 7, "Ada").unwrap().provider(), voxear_platform::Provider::Local);
}

#[test]
fn on_the_local_network_friends_are_invited_by_the_code() {
    let lan_port = 48000 + (std::process::id() % 900) as u16;
    let mut owner = game("Ada", lan_port);
    lobby::call(&mut owner, LobbyCall::Create, &json!({})).unwrap();
    run(&mut [&mut owner], 0.1);
    let invited = lobby::call(&mut owner, LobbyCall::Invite, &json!({})).unwrap();
    assert_eq!(invited["invited"], false, "no overlay to invite with");
    assert_eq!(invited["provider"], "local");
    assert!(invited["lobby"]["code"].as_str().is_some_and(|code| !code.is_empty()));
}

#[test]
fn steam_names_a_lobby_to_join_by_its_steam_id() {
    let start = lobby::LobbyStart::steam_lobby("109775241012345678").unwrap();
    assert_eq!(start, lobby::LobbyStart::Join(voxear_platform::LobbyId(109_775_241_012_345_678)));
    assert!(lobby::LobbyStart::steam_lobby("K7P2QX9M").is_err(), "Steam gives the number, not a code");
}

#[test]
fn platform_settings_read_their_provider() {
    let read: lobby::PlatformSettings = toml::from_str("provider = \"local\"\nsteam_app_id = 1234").unwrap();
    assert_eq!(read.provider, lobby::PlatformProvider::Local);
    assert_eq!(read.steam_app_id, 1234);
    assert!(!read.released, "never read from the project");
    let default: lobby::PlatformSettings = toml::from_str("").unwrap();
    assert_eq!((default.provider, default.steam_app_id), (lobby::PlatformProvider::Auto, 480));
}
