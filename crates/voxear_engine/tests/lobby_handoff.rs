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
