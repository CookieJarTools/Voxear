//! How games on the local network find each other's lobbies: a game
//! looking asks everyone at once, and each lobby's owner answers it alone.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::{Arc, Mutex};

/// The multicast group lobbies are asked for on.
pub const DISCOVERY_GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 86, 88);
/// The port they are asked for on, unless the project names another.
pub const DISCOVERY_PORT: u16 = 47777;

/// Asking for lobbies, and answering.
pub trait Discovery: Send + Sync {
    /// Asks every lobby owner within reach.
    fn ask(&mut self, packet: &[u8]);
    /// The next answer to this game's asking, and who sent it.
    fn answer(&mut self, buffer: &mut [u8]) -> Option<(usize, SocketAddr)>;
    /// Starts or stops hearing others ask, as a lobby's owner does.
    fn listen(&mut self, on: bool) -> io::Result<()>;
    /// The next question heard, and where its answer goes.
    fn question(&mut self, buffer: &mut [u8]) -> Option<(usize, SocketAddr)>;
    /// Answers a question.
    fn reply(&mut self, to: SocketAddr, packet: &[u8]);
}

/// Asking on a multicast group of the local network. Every game listening
/// on the group's port hears a question, several on one machine too. A
/// firewall must let the group's port in for games on other machines to be
/// found; games on one machine always find each other.
pub struct MulticastDiscovery {
    port: u16,
    asker: UdpSocket,
    listener: Option<UdpSocket>,
}

impl MulticastDiscovery {
    pub fn new(port: u16) -> io::Result<Self> {
        let asker = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))?;
        asker.set_nonblocking(true)?;
        asker.set_multicast_loop_v4(true)?;
        // Only the local network: no router passes it on.
        asker.set_multicast_ttl_v4(1)?;
        Ok(Self { port, asker, listener: None })
    }

    fn open_listener(&self) -> io::Result<UdpSocket> {
        use socket2::{Domain, Protocol, Socket, Type};
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        // Several games on one machine all hear the group.
        socket.set_reuse_address(true)?;
        #[cfg(all(unix, not(any(target_os = "solaris", target_os = "illumos"))))]
        socket.set_reuse_port(true)?;
        socket.set_nonblocking(true)?;
        socket.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, self.port)).into())?;
        socket.join_multicast_v4(&DISCOVERY_GROUP, &Ipv4Addr::UNSPECIFIED)?;
        // And on this machine alone, which a firewall keeping the network's multicast out still lets through.
        let _ = socket.join_multicast_v4(&DISCOVERY_GROUP, &Ipv4Addr::LOCALHOST);
        Ok(socket.into())
    }
}

impl Discovery for MulticastDiscovery {
    fn ask(&mut self, packet: &[u8]) {
        let group = SocketAddrV4::new(DISCOVERY_GROUP, self.port);
        // The network, then this machine on its own, so that games here find each other behind any firewall.
        // With no network to ask on there is nothing to find there; looking finds nothing.
        for over in [Ipv4Addr::UNSPECIFIED, Ipv4Addr::LOCALHOST] {
            let sent = socket2::SockRef::from(&self.asker)
                .set_multicast_if_v4(&over)
                .and_then(|()| self.asker.send_to(packet, group));
            if let Err(error) = sent {
                tracing::debug!("asking for lobbies over {over}: {error}");
            }
        }
    }

    fn answer(&mut self, buffer: &mut [u8]) -> Option<(usize, SocketAddr)> {
        receive(&self.asker, buffer)
    }

    fn listen(&mut self, on: bool) -> io::Result<()> {
        match (on, self.listener.is_some()) {
            (true, false) => self.listener = Some(self.open_listener()?),
            (false, true) => self.listener = None,
            _ => {}
        }
        Ok(())
    }

    fn question(&mut self, buffer: &mut [u8]) -> Option<(usize, SocketAddr)> {
        receive(self.listener.as_ref()?, buffer)
    }

    fn reply(&mut self, to: SocketAddr, packet: &[u8]) {
        if let Some(listener) = &self.listener {
            let _ = listener.send_to(packet, to);
        }
    }
}

fn receive(socket: &UdpSocket, buffer: &mut [u8]) -> Option<(usize, SocketAddr)> {
    loop {
        match socket.recv_from(buffer) {
            Ok(got) => return Some(got),
            Err(error) if error.kind() == io::ErrorKind::ConnectionReset => continue,
            Err(_) => return None,
        }
    }
}

type Inbox = VecDeque<(Vec<u8>, SocketAddr)>;

#[derive(Default)]
struct Board {
    listening: HashSet<SocketAddr>,
    questions: HashMap<SocketAddr, Inbox>,
    answers: HashMap<SocketAddr, Inbox>,
}

/// Asking in one process, for tests: every [`MemoryDiscovery`] made from
/// one board is on the same pretend network.
#[derive(Clone, Default)]
pub struct MemoryDiscoveryBoard(Arc<Mutex<Board>>);

impl MemoryDiscoveryBoard {
    pub fn new() -> Self {
        Self::default()
    }

    /// One game's asking and answering, from `address`.
    pub fn at(&self, address: SocketAddr) -> MemoryDiscovery {
        MemoryDiscovery { board: self.clone(), address }
    }
}

pub struct MemoryDiscovery {
    board: MemoryDiscoveryBoard,
    address: SocketAddr,
}

impl MemoryDiscovery {
    fn board(&self) -> std::sync::MutexGuard<'_, Board> {
        self.board.0.lock().expect("the board's lock")
    }
}

fn pop(inbox: Option<&mut Inbox>, buffer: &mut [u8]) -> Option<(usize, SocketAddr)> {
    let (packet, from) = inbox?.pop_front()?;
    let n = packet.len().min(buffer.len());
    buffer[..n].copy_from_slice(&packet[..n]);
    Some((n, from))
}

impl Discovery for MemoryDiscovery {
    fn ask(&mut self, packet: &[u8]) {
        let from = self.address;
        let mut board = self.board();
        let listening: Vec<SocketAddr> = board.listening.iter().copied().collect();
        for to in listening {
            board.questions.entry(to).or_default().push_back((packet.to_vec(), from));
        }
    }

    fn answer(&mut self, buffer: &mut [u8]) -> Option<(usize, SocketAddr)> {
        let address = self.address;
        pop(self.board().answers.get_mut(&address), buffer)
    }

    fn listen(&mut self, on: bool) -> io::Result<()> {
        let address = self.address;
        let mut board = self.board();
        if on {
            board.listening.insert(address);
        } else {
            board.listening.remove(&address);
            board.questions.remove(&address);
        }
        Ok(())
    }

    fn question(&mut self, buffer: &mut [u8]) -> Option<(usize, SocketAddr)> {
        let address = self.address;
        pop(self.board().questions.get_mut(&address), buffer)
    }

    fn reply(&mut self, to: SocketAddr, packet: &[u8]) {
        let from = self.address;
        self.board().answers.entry(to).or_default().push_back((packet.to_vec(), from));
    }
}
