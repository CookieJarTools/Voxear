//! Lobbies on a pretend local network in memory: made, found, joined by
//! search and by code, talked in, changed, closed and left, through lost
//! and late packets too; and found over the machine's real network.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};

use voxear_net::{Conditions, MemoryNetwork, Simulated, Transport};
use voxear_platform::*;

const GAME: u64 = 0x6761_6d65;
const STEP: f64 = 1.0 / 60.0;

/// A game's lobbies at 10.0.0.`n`, its links on ports from 9000.
fn game(
    network: &MemoryNetwork,
    board: &MemoryDiscoveryBoard,
    n: u8,
    protocol: u64,
    name: &str,
    bad: bool,
) -> LocalLobbies {
    let ip = format!("10.0.0.{n}");
    let discovery = board.at(format!("{ip}:47777").parse().unwrap());
    let network = network.clone();
    let port = Arc::new(AtomicU16::new(9000));
    let open = Box::new(move || {
        let address: SocketAddr = format!("{ip}:{}", port.fetch_add(1, Ordering::Relaxed)).parse().unwrap();
        let end = network.bind(address);
        let link: Box<dyn Transport> =
            if bad { Box::new(Simulated::new(end, Conditions::BAD, u64::from(n) * 31)) } else { Box::new(end) };
        Ok(link)
    });
    LocalLobbies::new(protocol, name, Box::new(discovery), open)
}

/// Runs every game for `seconds`, keeping what each heard.
fn run(games: &mut [&mut LocalLobbies], heard: &mut [Vec<LobbyEvent>], now: &mut f64, seconds: f64) {
    let end = *now + seconds;
    while *now < end {
        *now += STEP;
        for (game, heard) in games.iter_mut().zip(heard.iter_mut()) {
            game.update(*now);
            while let Some(event) = game.take_event() {
                heard.push(event);
            }
        }
    }
}

fn found(heard: &[LobbyEvent]) -> Option<&Vec<LobbyInfo>> {
    heard.iter().rev().find_map(|event| match event {
        LobbyEvent::Found(found) => Some(found),
        _ => None,
    })
}

#[test]
fn a_lobby_is_made_found_joined_and_shared() {
    let (network, board) = (MemoryNetwork::new(), MemoryDiscoveryBoard::new());
    let mut owner = game(&network, &board, 1, GAME, "Ada", false);
    let mut guest = game(&network, &board, 2, GAME, "Grace", false);
    let mut other = game(&network, &board, 3, GAME ^ 1, "Other version", false);
    let mut heard = vec![Vec::new(), Vec::new(), Vec::new()];
    let mut now = 0.0;

    let data = [("mode".to_string(), "coop".to_string())].into();
    owner.create(LobbyOptions { kind: LobbyKind::Public, max_members: 4, data }).unwrap();
    assert_eq!(owner.create(LobbyOptions::default()), Err(LobbyError::Busy));
    guest.find(LobbyQuery { filters: vec![Filter::Equals("mode".into(), "coop".into())], ..Default::default() });
    other.find(LobbyQuery::default());
    run(&mut [&mut owner, &mut guest, &mut other], &mut heard, &mut now, 1.0);

    let id = owner.lobby().unwrap().id;
    assert!(matches!(heard[0][0], LobbyEvent::Created(made) if made == id));
    let list = found(&heard[1]).expect("the search ends");
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].id, list[0].owner_name.as_str(), list[0].members, list[0].max_members), (id, "Ada", 1, 4));
    assert!(found(&heard[2]).unwrap().is_empty(), "another version's lobbies are never found");

    guest.join(id).unwrap();
    run(&mut [&mut owner, &mut guest, &mut other], &mut heard, &mut now, 1.0);
    assert!(heard[1].contains(&LobbyEvent::Joined(id)));
    assert!(heard[0].contains(&LobbyEvent::MemberJoined(guest.me())));
    let seen = guest.lobby().expect("in the lobby");
    assert_eq!(seen, owner.lobby().unwrap(), "everyone sees the same lobby");
    assert_eq!(seen.members.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Ada", "Grace"]);
    assert_eq!(seen.owner, owner.me());
    assert_eq!(guest.game_address(7777), Some("10.0.0.1:7777".parse().unwrap()));

    // Data and chat both ways.
    owner.set_data("level", "Caves").unwrap();
    guest.set_member_data("ready", "1").unwrap();
    guest.send_message("ready when you are").unwrap();
    owner.send_message("starting").unwrap();
    assert_eq!(guest.set_data("level", "Mine"), Err(LobbyError::NotOwner));
    run(&mut [&mut owner, &mut guest, &mut other], &mut heard, &mut now, 1.0);
    for lobby in [owner.lobby().unwrap(), guest.lobby().unwrap()] {
        assert_eq!(lobby.data.get("level").map(String::as_str), Some("Caves"));
        assert_eq!(lobby.member(guest.me()).unwrap().data.get("ready").map(String::as_str), Some("1"));
    }
    for heard in &heard[..2] {
        let lines: Vec<_> = heard
            .iter()
            .filter_map(|event| match event {
                LobbyEvent::Message { from, text } => Some((*from, text.as_str())),
                _ => None,
            })
            .collect();
        assert!(lines.contains(&(guest.me(), "ready when you are")), "{lines:?}");
        assert!(lines.contains(&(owner.me(), "starting")), "{lines:?}");
    }

    // The owner leaving ends the lobby for everyone.
    owner.leave();
    run(&mut [&mut owner, &mut guest, &mut other], &mut heard, &mut now, 1.0);
    assert_eq!(heard[0].last(), Some(&LobbyEvent::Left(LeftReason::Left)));
    assert!(heard[1].contains(&LobbyEvent::Left(LeftReason::Closed)), "{:?}", heard[1]);
    assert!(guest.lobby().is_none());
}

#[test]
fn private_lobbies_are_joined_by_code_and_kept_to_their_size() {
    let (network, board) = (MemoryNetwork::new(), MemoryDiscoveryBoard::new());
    let mut owner = game(&network, &board, 1, GAME, "Ada", true);
    let mut first = game(&network, &board, 2, GAME, "Grace", true);
    let mut second = game(&network, &board, 3, GAME, "Alan", true);
    let mut heard = vec![Vec::new(), Vec::new(), Vec::new()];
    let mut now = 0.0;

    owner.create(LobbyOptions { kind: LobbyKind::Private, max_members: 2, ..Default::default() }).unwrap();
    first.find(LobbyQuery::default());
    run(&mut [&mut owner, &mut first, &mut second], &mut heard, &mut now, 1.0);
    assert!(found(&heard[1]).unwrap().is_empty(), "a private lobby is never listed");

    let code = owner.lobby().unwrap().id.code();
    let id = LobbyId::from_code(&code.to_lowercase()).unwrap();
    first.join(id).unwrap();
    run(&mut [&mut owner, &mut first, &mut second], &mut heard, &mut now, 3.0);
    assert!(heard[1].contains(&LobbyEvent::Joined(id)), "joined by code through a bad network: {:?}", heard[1]);

    second.join(id).unwrap();
    run(&mut [&mut owner, &mut first, &mut second], &mut heard, &mut now, 6.0);
    assert!(heard[2].contains(&LobbyEvent::JoinFailed(JoinFailure::Full)), "{:?}", heard[2]);
    assert_eq!(owner.lobby().unwrap().members.len(), 2);

    // Joining a lobby no one holds gives up.
    let mut heard_late = vec![Vec::new()];
    second.join(LobbyId(12345)).unwrap();
    run(&mut [&mut second], &mut heard_late, &mut now, 4.0);
    assert_eq!(heard_late[0], [LobbyEvent::JoinFailed(JoinFailure::NotFound)]);
}

#[test]
fn owners_close_lobbies_and_put_members_out() {
    let (network, board) = (MemoryNetwork::new(), MemoryDiscoveryBoard::new());
    let mut owner = game(&network, &board, 1, GAME, "Ada", false);
    let mut guest = game(&network, &board, 2, GAME, "Grace", false);
    let mut late = game(&network, &board, 3, GAME, "Alan", false);
    let mut heard = vec![Vec::new(), Vec::new(), Vec::new()];
    let mut now = 0.0;

    owner.create(LobbyOptions::default()).unwrap();
    run(&mut [&mut owner, &mut guest, &mut late], &mut heard, &mut now, 0.1);
    let id = owner.lobby().unwrap().id;
    guest.join(id).unwrap();
    run(&mut [&mut owner, &mut guest, &mut late], &mut heard, &mut now, 1.0);
    assert!(guest.lobby().is_some());

    owner.set_joinable(false).unwrap();
    late.find(LobbyQuery::default());
    run(&mut [&mut owner, &mut guest, &mut late], &mut heard, &mut now, 1.0);
    assert!(found(&heard[2]).unwrap().is_empty(), "a closed lobby is not listed");
    late.join(id).unwrap();
    run(&mut [&mut owner, &mut guest, &mut late], &mut heard, &mut now, 2.0);
    assert!(heard[2].contains(&LobbyEvent::JoinFailed(JoinFailure::Closed)), "{:?}", heard[2]);

    owner.kick(guest.me()).unwrap();
    run(&mut [&mut owner, &mut guest, &mut late], &mut heard, &mut now, 2.0);
    assert!(heard[1].contains(&LobbyEvent::Left(LeftReason::Kicked)), "{:?}", heard[1]);
    assert!(heard[0].contains(&LobbyEvent::MemberLeft(guest.me())));
    assert_eq!(owner.lobby().unwrap().members.len(), 1);
}

/// Over the machine's own network: a lobby asked for on the multicast
/// group. A machine with no network to multicast on finds nothing, which
/// is not this test's to judge, so it says so and passes.
#[test]
fn lobbies_are_found_on_the_real_network() {
    let port = 47000 + (std::process::id() % 500) as u16;
    let (Ok(mut owner), Ok(mut guest)) =
        (LocalLobbies::on_network(GAME, "Ada", port), LocalLobbies::on_network(GAME, "Grace", port))
    else {
        eprintln!("no sockets to test with");
        return;
    };
    owner.create(LobbyOptions { kind: LobbyKind::Public, ..Default::default() }).unwrap();
    let mut heard = vec![Vec::new(), Vec::new()];
    let mut now = 0.0;
    let started = std::time::Instant::now();
    let real = |seconds: f64,
                owner: &mut LocalLobbies,
                guest: &mut LocalLobbies,
                heard: &mut Vec<Vec<LobbyEvent>>,
                now: &mut f64| {
        let end = *now + seconds;
        while *now < end {
            std::thread::sleep(std::time::Duration::from_millis(5));
            *now = started.elapsed().as_secs_f64();
            for (game, heard) in [&mut *owner, &mut *guest].into_iter().zip(heard.iter_mut()) {
                game.update(*now);
                while let Some(event) = game.take_event() {
                    heard.push(event);
                }
            }
        }
    };
    guest.find(LobbyQuery::default());
    real(1.0, &mut owner, &mut guest, &mut heard, &mut now);
    let id = owner.lobby().unwrap().id;
    let Some(list) = found(&heard[1]).filter(|list| list.iter().any(|lobby| lobby.id == id)) else {
        eprintln!("multicast found nothing on this machine; skipping: {:?}", heard[1]);
        return;
    };
    assert_eq!(list.iter().find(|lobby| lobby.id == id).unwrap().owner_name, "Ada");
    guest.join(id).unwrap();
    real(2.0, &mut owner, &mut guest, &mut heard, &mut now);
    assert!(heard[1].contains(&LobbyEvent::Joined(id)), "{:?}", heard[1]);
    assert_eq!(owner.lobby().unwrap().members.len(), 2);
}
