//! The game's packets over Steam's relay (`ISteamNetworkingMessages`):
//! players reach each other by Steam ID, through Steam's servers, with no
//! port to open and no address shown. Voxear's own encrypted connections
//! go over it as over UDP.
//!
//! `voxear_net` addresses everything by `SocketAddr`, so each Steam ID
//! stands in as an IPv6 address in the private range: a fixed first half,
//! and the Steam ID as the second.

use std::collections::VecDeque;
use std::net::{Ipv6Addr, SocketAddr, SocketAddrV6};

use voxear_net::Transport;

use super::api::{NetMessage, Steam};
use super::callbacks::{identity, identity_steam_id};

/// The first 64 bits of every stand-in address, in the private range
/// `fd00::/8`.
const PREFIX: [u16; 4] = [0xfd76, 0x6f78, 0x6561, 0x7200];
/// The port every stand-in address carries: Steam IDs need none.
pub const STAND_IN_PORT: u16 = 27015;
/// The channel the game's packets go on.
const CHANNEL: i32 = 0;
/// `k_nSteamNetworkingSend_UnreliableNoNagle | k_nSteamNetworkingSend_AutoRestartBrokenSession`:
/// `voxear_net` keeps its own order and resends, and a session Steam lost is
/// opened again.
const SEND_FLAGS: i32 = 1 | 32;
/// The most messages taken from Steam at once.
const TAKE: usize = 64;

/// The address a Steam ID stands in as.
pub fn stand_in(steam_id: u64) -> SocketAddr {
    let [a, b, c, d] = PREFIX;
    let id = |shift: u32| (steam_id >> shift) as u16;
    let address = Ipv6Addr::new(a, b, c, d, id(48), id(32), id(16), id(0));
    SocketAddr::V6(SocketAddrV6::new(address, STAND_IN_PORT, 0, 0))
}

/// The Steam ID an address stands in for, if it is a stand-in.
pub fn steam_id_of(address: SocketAddr) -> Option<u64> {
    let SocketAddr::V6(address) = address else { return None };
    let parts = address.ip().segments();
    (parts[..4] == PREFIX).then(|| parts[4..].iter().fold(0u64, |id, part| (id << 16) | u64::from(*part)))
}

/// Packets to and from players by their Steam IDs, through Steam's relay.
pub struct SteamTransport {
    steam: &'static Steam,
    me: SocketAddr,
    received: VecDeque<(Vec<u8>, SocketAddr)>,
}

impl SteamTransport {
    /// Packets over Steam's relay, with Steam running for this game.
    pub fn open() -> Option<Self> {
        let steam = super::api::get()?;
        // SAFETY: as in api.rs's `start`.
        unsafe {
            if !steam.net_utils.is_null() {
                (steam.fns.init_relay)(steam.net_utils);
            }
        }
        Some(Self { steam, me: stand_in(steam.me()), received: VecDeque::new() })
    }

    fn take_from_steam(&mut self) {
        let mut messages = [std::ptr::null_mut::<NetMessage>(); TAKE];
        // SAFETY: as in api.rs's `start`; each message Steam gave is read, then released once.
        unsafe {
            let count =
                (self.steam.fns.receive_messages)(self.steam.messages, CHANNEL, messages.as_mut_ptr(), TAKE as i32);
            for message in messages.iter().take(count.max(0) as usize).copied().filter(|m| !m.is_null()) {
                let read = &*message;
                if let Some(from) = identity_steam_id(&read.peer)
                    && !read.data.is_null()
                    && read.size > 0
                {
                    let bytes = std::slice::from_raw_parts(read.data.cast::<u8>(), read.size as usize).to_vec();
                    self.received.push_back((bytes, stand_in(from)));
                }
                (self.steam.fns.release_message)(message);
            }
        }
    }
}

impl Transport for SteamTransport {
    fn send(&mut self, to: SocketAddr, packet: &[u8]) {
        let Some(steam_id) = steam_id_of(to) else {
            tracing::warn!("{to} is not a player on Steam; Steam's relay reaches players only");
            return;
        };
        let to = identity(steam_id);
        // SAFETY: as in api.rs's `start`; Steam copies the packet before it returns.
        unsafe {
            (self.steam.fns.send_message)(
                self.steam.messages,
                to.as_ptr(),
                packet.as_ptr().cast(),
                packet.len() as u32,
                SEND_FLAGS,
                CHANNEL,
            );
        }
    }

    fn receive(&mut self, buffer: &mut [u8]) -> Option<(usize, SocketAddr)> {
        if self.received.is_empty() {
            self.take_from_steam();
        }
        let (packet, from) = self.received.pop_front()?;
        let length = packet.len().min(buffer.len());
        buffer[..length].copy_from_slice(&packet[..length]);
        Some((length, from))
    }

    fn local_addr(&self) -> SocketAddr {
        self.me
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_ids_stand_in_as_private_addresses_and_back() {
        for id in [0u64, 1, 76_561_197_960_287_930, 109_775_241_012_345_678, u64::MAX] {
            let address = stand_in(id);
            assert_eq!(steam_id_of(address), Some(id));
            assert_eq!(address.port(), STAND_IN_PORT);
            let SocketAddr::V6(v6) = address else { panic!("an IPv6 address") };
            assert!(v6.ip().is_unique_local(), "{v6} is in the private range");
        }
        assert_ne!(stand_in(1), stand_in(2));
    }

    #[test]
    fn other_addresses_stand_in_for_no_one() {
        assert_eq!(steam_id_of("127.0.0.1:7777".parse().unwrap()), None);
        assert_eq!(steam_id_of("[::1]:7777".parse().unwrap()), None);
        assert_eq!(steam_id_of("[fd76:6f78:6561:7201::5]:7777".parse().unwrap()), None);
        // Any port: a Steam ID needs none.
        let mut address = stand_in(42);
        address.set_port(9);
        assert_eq!(steam_id_of(address), Some(42));
    }
}
