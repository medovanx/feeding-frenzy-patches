//! Online rooms for up to five players: one hosts a room, the others find it and join.
//!
//! Finding rooms: a player looking for rooms asks on UDP port 47321 ("FFLAN8?", sent to
//! every network's broadcast address, to this PC and to the address in ffmod.ini); every
//! open room answers with its name, port, player count and whether it is racing.
//!
//! In a room the host is the hub: each player talks to the host over TCP 47322 with short
//! messages, [u16 length][u8 type][payload], and the host passes on what the others need
//! (the room's player list with everyone's name and fish colour, each fish's position and
//! score, the race's start).

use crate::log;
use socket2::{Domain, Protocol, Socket, Type};
use std::collections::{BTreeMap, VecDeque};
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const MAX_PLAYERS: usize = 5;
pub const COLORS: i32 = 9; // fish colours: 0 is the fish as drawn, 1-8 tints
pub const SPECIES: i32 = 8; // fish species: 0 is the stage's own fish, 1-7 a player fish of the game

const UDP_PORT: u16 = 47321;
const TCP_PORT: u16 = 47322;
// Version 8: the player list carries addresses, so the room outlives its host. 7: rooms start
// their race themselves and players can take back Ready (6 sent each
// fish's size, 5 shared the sea, 4 added species, 3 colours); older games do not see these
// rooms (and the other way round).
pub const VERSION: u32 = 9;
const PREFIX: &str = "FFLAN"; // queries are "FFLAN<version>?", answers "FFLAN<version>|..."

/// The room version this game speaks (FFMOD_PROTO overrides it, for fftest only).
fn version() -> u32 {
    std::env::var("FFMOD_PROTO").ok().and_then(|v| v.parse().ok()).unwrap_or(VERSION)
}
const MAX_NAME: usize = 24;

const HELLO: u8 = 1;
const ACTION: u8 = 2;
const STATE: u8 = 3;
const BYE: u8 = 4;
const WELCOME: u8 = 5;
const REJECT: u8 = 6;
const ROSTER: u8 = 7;
const READY: u8 = 8;
const SEA: u8 = 9; // host -> players: the fish in the host's sea (see sea.rs)
const UNREADY: u8 = 10; // player -> host: not ready after all
const PROFILE: u8 = 11; // player -> host: a new name, fish colour or species (as hello)

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    None,
    Host,
    Guest,
    Browsing,
}

/// One fish, as sent 20 times a second (the same bytes as the C++ version sent).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FishState {
    pub stage: [u8; 64], // stage friendly name; empty when not in a stage
    pub x: f32,          // world position
    pub y: f32,
    pub sx: f32, // scale; sx < 0 means facing right
    pub sy: f32,
    pub score: i32,
    pub alive: u8,
    pub mode: u8,    // 0 normal, 1 time attack
    pub waiting: u8, // 1: on a stage's start (or end) screen, not swimming
    pub size: f32,   // the fish's size, as the game compares fish (+0x174)
}

impl Default for FishState {
    fn default() -> Self {
        FishState {
            stage: [0; 64],
            x: 0.0,
            y: 0.0,
            sx: 0.0,
            sy: 0.0,
            score: 0,
            alive: 0,
            mode: 0,
            waiting: 0,
            size: 0.0,
        }
    }
}

impl FishState {
    const SIZE: usize = std::mem::size_of::<FishState>();

    pub fn stage_name(&self) -> String {
        let end = self.stage.iter().position(|&b| b == 0).unwrap_or(self.stage.len());
        saf::latin1(&self.stage[..end])
    }

    pub fn set_stage(&mut self, s: &str) {
        let b = saf::to_latin1(s);
        let n = b.len().min(self.stage.len() - 1);
        self.stage = [0; 64];
        self.stage[..n].copy_from_slice(&b[..n]);
    }

    fn to_bytes(self) -> Vec<u8> {
        // SAFETY: plain old data, read as bytes.
        unsafe { std::slice::from_raw_parts(&self as *const _ as *const u8, Self::SIZE).to_vec() }
    }

    fn from_bytes(b: &[u8]) -> Option<FishState> {
        if b.len() != Self::SIZE {
            return None;
        }
        let mut s = FishState::default();
        // SAFETY: every bit pattern is a valid FishState.
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), &mut s as *mut _ as *mut u8, Self::SIZE) };
        s.stage[63] = 0;
        Some(s)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Room {
    pub name: String,    // "Host's room"
    pub address: String, // where it answered from
    pub port: u16,
    pub players: i32,
    pub max: i32,
    pub racing: bool,
    pub version: u32, // the room's version: only a room of this game's own can be joined
}

#[derive(Clone, Debug, Default)]
pub struct Player {
    pub id: i32, // 0 is the host
    pub name: String,
    pub ready: bool,
    pub color: i32,
    pub species: i32,
    pub address: String, // as the host reaches them (empty for the host): who takes over if it goes
}

/// When the host is gone: take over the room, or join whoever does.
pub enum Migration {
    Host,
    Join(Room),
}

/// What to do now that the host is gone (once).
pub fn take_migration() -> Option<Migration> {
    shared().migration.take()
}

#[derive(Clone)]
pub struct RemoteFish {
    pub id: i32,
    pub name: String,
    pub color: i32,
    pub species: i32,
    pub state: FishState,
    pub age_ms: u32, // since the last update
}

struct SeenRoom {
    room: Room,
    seen: Instant,
}

/// Shared with the game's thread.
struct Shared {
    status: String,
    my_name: String,
    my_color: i32,
    my_species: i32,
    room_name: String,
    roster: Vec<Player>,
    actions: VecDeque<String>,
    events: VecDeque<String>,
    remotes: BTreeMap<i32, (FishState, Instant)>,
    sea: Option<Vec<u8>>,         // the host's sea, as last received
    migration: Option<Migration>, // the host is gone: what this game does now
    rooms: Vec<SeenRoom>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared {
    status: String::new(),
    my_name: String::new(),
    my_color: 0,
    my_species: 0,
    room_name: String::new(),
    roster: Vec::new(),
    actions: VecDeque::new(),
    events: VecDeque::new(),
    remotes: BTreeMap::new(),
    sea: None,
    migration: None,
    rooms: Vec::new(),
});

const NONE: u8 = 0;
const HOST: u8 = 1;
const GUEST: u8 = 2;
const BROWSING: u8 = 3;
static ROLE: AtomicU8 = AtomicU8::new(NONE);
static CONNECTED: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
static RACING: AtomicBool = AtomicBool::new(false);
static MY_ID: AtomicI32 = AtomicI32::new(-1);
static THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

/// Guest: the connection to the host (a clone used for sending).
static TO_HOST: Mutex<Option<TcpStream>> = Mutex::new(None);

/// Host: a player's connection.
struct Client {
    id: i32, // -1 until it said hello and was let in
    name: String,
    ready: bool,
    color: i32,
    species: i32,
    address: String, // where it connected from
    out: TcpStream,
}

/// Host: the players' connections, by connection number.
static CLIENTS: Mutex<BTreeMap<u64, Client>> = Mutex::new(BTreeMap::new());

fn shared() -> std::sync::MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

fn set_role(r: Role) {
    ROLE.store(
        match r {
            Role::None => NONE,
            Role::Host => HOST,
            Role::Guest => GUEST,
            Role::Browsing => BROWSING,
        },
        Ordering::SeqCst,
    );
}

fn set_status(s: &str) {
    let mut g = shared();
    if g.status != s {
        log!("net: {s}");
    }
    g.status = s.to_string();
}

fn event(s: &str) {
    log!("net event: {s}");
    shared().events.push_back(s.to_string());
}

fn clean_name(n: &str) -> String {
    let mut out: String = n.chars().map(|c| if (c as u32) < 32 || c == '|' { ' ' } else { c }).collect();
    if out.len() > MAX_NAME {
        let mut cut = MAX_NAME;
        while !out.is_char_boundary(cut) {
            cut -= 1;
        }
        out.truncate(cut);
    }
    if out.is_empty() { "Player".into() } else { out }
}

fn frame(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut f = Vec::with_capacity(3 + body.len());
    f.extend_from_slice(&((body.len() + 1) as u16).to_le_bytes());
    f.push(kind);
    f.extend_from_slice(body);
    f
}

fn send(s: &mut TcpStream, kind: u8, body: &[u8]) -> bool {
    s.write_all(&frame(kind, body)).is_ok()
}

/// Takes one whole message off the front of `inbuf`: Some((type, body)), None when more
/// bytes are needed. Err when the stream is garbage.
fn next_frame(inbuf: &mut Vec<u8>) -> Result<Option<(u8, Vec<u8>)>, ()> {
    if inbuf.len() < 3 {
        return Ok(None);
    }
    let total = u16::from_le_bytes([inbuf[0], inbuf[1]]) as usize;
    if total == 0 {
        return Err(());
    }
    if inbuf.len() < 2 + total {
        return Ok(None);
    }
    let kind = inbuf[2];
    let body = inbuf[3..2 + total].to_vec();
    inbuf.drain(..2 + total);
    Ok(Some((kind, body)))
}

/// Every IPv4 address of this PC with its network mask.
fn local_networks() -> Vec<(u32, u32)> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetIpAddrTable, MIB_IPADDRTABLE};
    let mut out = Vec::new();
    unsafe {
        let mut size = 0u32;
        GetIpAddrTable(std::ptr::null_mut(), &mut size, 0);
        if size == 0 {
            return out;
        }
        let mut buf = vec![0u32; (size as usize).div_ceil(4)];
        let t = buf.as_mut_ptr() as *mut MIB_IPADDRTABLE;
        if GetIpAddrTable(t, &mut size, 0) != 0 {
            return out;
        }
        let rows = std::slice::from_raw_parts((*t).table.as_ptr(), (*t).dwNumEntries as usize);
        for r in rows {
            // dwAddr and dwMask are in network order.
            let a = u32::from_be(r.dwAddr);
            if a == 0 || a >> 24 == 127 {
                continue;
            }
            out.push((a, u32::from_be(r.dwMask)));
        }
    }
    out
}

fn local_addresses() -> String {
    local_networks().iter().map(|(a, _)| Ipv4Addr::from(*a).to_string()).collect::<Vec<_>>().join(", ")
}

/// Where to ask for rooms: every network this PC is on, this PC itself, and the address
/// from ffmod.ini.
fn query_targets(extra: &str) -> Vec<Ipv4Addr> {
    let mut out: Vec<Ipv4Addr> = vec![Ipv4Addr::BROADCAST, Ipv4Addr::LOCALHOST];
    let mut add = |a: Ipv4Addr| {
        if !out.contains(&a) {
            out.push(a);
        }
    };
    for (a, m) in local_networks() {
        if m != 0 {
            add(Ipv4Addr::from(a | !m));
        }
    }
    if !extra.is_empty()
        && let Ok(addrs) = (extra, 0).to_socket_addrs()
    {
        for a in addrs {
            if let SocketAddr::V4(v4) = a {
                add(*v4.ip());
                break;
            }
        }
    }
    out
}

// ---- host ---------------------------------------------------------------------------

fn encode_roster(r: &[Player]) -> Vec<u8> {
    let mut out = vec![r.len() as u8];
    for p in r {
        let name = saf::to_latin1(&p.name);
        out.extend_from_slice(&[p.id as u8, p.ready as u8, p.color as u8, p.species as u8]);
        let ip: Ipv4Addr = p.address.parse().unwrap_or(Ipv4Addr::UNSPECIFIED);
        out.extend_from_slice(&ip.octets());
        out.push(name.len() as u8);
        out.extend_from_slice(&name);
    }
    out
}

fn decode_roster(b: &[u8]) -> Vec<Player> {
    let mut r = Vec::new();
    let Some(&n) = b.first() else { return r };
    let mut i = 1;
    while r.len() < n as usize && i + 9 <= b.len() {
        let len = b[i + 8] as usize;
        let (id, ready, color, species) =
            (b[i] as i32, b[i + 1] != 0, b[i + 2] as i32 % COLORS, b[i + 3] as i32 % SPECIES);
        let ip = Ipv4Addr::new(b[i + 4], b[i + 5], b[i + 6], b[i + 7]);
        let address = if ip.is_unspecified() { String::new() } else { ip.to_string() };
        i += 9;
        if i + len > b.len() {
            break;
        }
        r.push(Player { id, name: saf::latin1(&b[i..i + len]), ready, color, species, address });
        i += len;
    }
    r
}

/// Send to every player in the room but `except`.
fn send_to_clients(clients: &mut BTreeMap<u64, Client>, kind: u8, body: &[u8], except: i32) {
    let f = frame(kind, body);
    for c in clients.values_mut() {
        if c.id >= 0 && c.id != except {
            let _ = c.out.write_all(&f);
        }
    }
}

fn publish_roster() {
    let (name, color, species) = {
        let g = shared();
        (g.my_name.clone(), g.my_color, g.my_species)
    };
    let mut clients = CLIENTS.lock().unwrap();
    let mut r = vec![Player { id: 0, name, ready: true, color, species, address: String::new() }];
    let mut others: Vec<Player> = clients
        .values()
        .filter(|c| c.id >= 0)
        .map(|c| Player {
            id: c.id,
            name: c.name.clone(),
            ready: c.ready,
            color: c.color,
            species: c.species,
            address: c.address.clone(),
        })
        .collect();
    others.sort_by_key(|p| p.id);
    r.extend(others);
    shared().roster = r.clone();
    send_to_clients(&mut clients, ROSTER, &encode_roster(&r), -1);
}

fn welcomed() -> usize {
    CLIENTS.lock().unwrap().values().filter(|c| c.id >= 0).count()
}

fn drop_client(key: u64) {
    let c = CLIENTS.lock().unwrap().remove(&key);
    if let Some(c) = c {
        let _ = c.out.shutdown(Shutdown::Both);
        if c.id >= 0 {
            shared().remotes.remove(&c.id);
            event(&format!("{} left the room", c.name));
            publish_roster();
        }
    }
}

/// Returns false when the player must be dropped.
fn host_handle(key: u64, kind: u8, body: &[u8]) -> bool {
    let id = match CLIENTS.lock().unwrap().get(&key) {
        Some(c) => c.id,
        None => return false,
    };
    if id < 0 && kind != HELLO {
        return false;
    }
    match kind {
        HELLO => {
            if id >= 0 {
                return true;
            }
            // [u8 colour][u8 species] then the name.
            let color = body.first().map_or(0, |&c| c as i32 % COLORS);
            let species = body.get(1).map_or(0, |&s| s as i32 % SPECIES);
            let name = clean_name(&saf::latin1(body.get(2..).unwrap_or(&[])));
            let mut clients = CLIENTS.lock().unwrap();
            if clients.values().filter(|c| c.id >= 0).count() >= MAX_PLAYERS - 1 {
                let c = clients.get_mut(&key).unwrap();
                send(&mut c.out, REJECT, format!("The room is full ({MAX_PLAYERS} players)").as_bytes());
                log!("turned away {name}: the room is full");
                return false;
            }
            let mut new_id = 1;
            while clients.values().any(|c| c.id == new_id) {
                new_id += 1;
            }
            let c = clients.get_mut(&key).unwrap();
            c.id = new_id;
            c.name = name.clone();
            c.color = color;
            c.species = species;
            send(&mut c.out, WELCOME, &[new_id as u8]);
            drop(clients);
            event(&format!("{name} joined the room"));
            publish_roster();
            true
        }
        PROFILE => {
            // [u8 colour][u8 species] then the name, as in hello.
            let color = body.first().map_or(0, |&c| c as i32 % COLORS);
            let species = body.get(1).map_or(0, |&s| s as i32 % SPECIES);
            let name = clean_name(&saf::latin1(body.get(2..).unwrap_or(&[])));
            let old = {
                let mut clients = CLIENTS.lock().unwrap();
                let c = clients.get_mut(&key).unwrap();
                let old = c.name.clone();
                if !name.trim().is_empty() {
                    c.name = name;
                }
                c.color = color;
                c.species = species;
                (old, c.name.clone())
            };
            log!("{} changed their fish: now {}, colour {color}, species {species}", old.0, old.1);
            publish_roster();
            true
        }
        READY | UNREADY => {
            let ready = kind == READY;
            let name = {
                let mut clients = CLIENTS.lock().unwrap();
                let c = clients.get_mut(&key).unwrap();
                c.ready = ready;
                c.name.clone()
            };
            log!("{name} is {}", if ready { "ready" } else { "not ready" });
            publish_roster();
            true
        }
        ACTION => {
            shared().actions.push_back(saf::latin1(body));
            send_to_clients(&mut CLIENTS.lock().unwrap(), ACTION, body, id);
            true
        }
        STATE => {
            if body.len() != 1 + FishState::SIZE {
                return true;
            }
            if let Some(s) = FishState::from_bytes(&body[1..]) {
                shared().remotes.insert(id, (s, Instant::now()));
            }
            let mut fixed = body.to_vec();
            fixed[0] = id as u8;
            send_to_clients(&mut CLIENTS.lock().unwrap(), STATE, &fixed, id);
            true
        }
        BYE => false,
        _ => true,
    }
}

/// A player's connection: read messages until it closes or the room closes.
fn client_reader(key: u64, mut s: TcpStream) {
    let _ = s.set_read_timeout(Some(Duration::from_millis(200)));
    let mut inbuf = Vec::new();
    let mut buf = [0u8; 4096];
    'conn: while !STOP.load(Ordering::SeqCst) {
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                inbuf.extend_from_slice(&buf[..n]);
                loop {
                    match next_frame(&mut inbuf) {
                        Ok(Some((kind, body))) => {
                            if !host_handle(key, kind, &body) {
                                break 'conn;
                            }
                        }
                        Ok(None) => break,
                        Err(()) => break 'conn,
                    }
                }
                if inbuf.len() > 65536 {
                    break;
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
    }
    if !STOP.load(Ordering::SeqCst) {
        drop_client(key);
    }
}

fn host_thread() {
    let listener = match TcpListener::bind(("0.0.0.0", TCP_PORT)) {
        Ok(l) => l,
        Err(_) => {
            set_status("Could not open port 47322 (is another game hosting on this PC?)");
            set_role(Role::None);
            return;
        }
    };
    let _ = listener.set_nonblocking(true);
    let udp = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).ok().and_then(|s| {
        let _ = s.set_reuse_address(true);
        s.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, UDP_PORT).into()).ok()?;
        let u: UdpSocket = s.into();
        let _ = u.set_read_timeout(Some(Duration::from_millis(50)));
        Some(u)
    });
    CONNECTED.store(true, Ordering::SeqCst);
    MY_ID.store(0, Ordering::SeqCst);
    publish_roster();
    let addrs = local_addresses();
    set_status(&format!("Room open on {}", if addrs.is_empty() { "this PC" } else { &addrs }));

    let mut readers: Vec<JoinHandle<()>> = Vec::new();
    let mut next_key = 0u64;
    let mut buf = [0u8; 512];
    while !STOP.load(Ordering::SeqCst) {
        while let Ok((s, from)) = listener.accept() {
            let address = match from.ip() {
                std::net::IpAddr::V4(v4) => v4.to_string(),
                _ => String::new(),
            };
            let _ = s.set_nonblocking(false);
            let _ = s.set_nodelay(true);
            let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
            let Ok(out) = s.try_clone() else { continue };
            let mut clients = CLIENTS.lock().unwrap();
            if clients.len() >= 16 {
                continue;
            }
            next_key += 1;
            clients.insert(
                next_key,
                Client { id: -1, name: String::new(), ready: false, color: 0, species: 0, address, out },
            );
            let key = next_key;
            readers.push(std::thread::spawn(move || client_reader(key, s)));
        }
        match &udp {
            Some(u) => {
                // Any version's question gets an answer (with this room's version), so newer
                // and older games can show the room as one they cannot join.
                if let Ok((n, from)) = u.recv_from(&mut buf)
                    && let q = saf::latin1(&buf[..n])
                    && q.starts_with(PREFIX)
                    && q.ends_with('?')
                {
                    // (one lock at a time: the roster code takes CLIENTS, then SHARED)
                    let room = shared().room_name.clone();
                    let players = welcomed() + 1;
                    let reply = format!(
                        "{PREFIX}{}|{room}|{TCP_PORT}|{players}|{MAX_PLAYERS}|{}",
                        version(),
                        if RACING.load(Ordering::SeqCst) { "1" } else { "0" }
                    );
                    let _ = u.send_to(&saf::to_latin1(&reply), from);
                }
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
        readers.retain(|r| !r.is_finished());
    }
    {
        let mut clients = CLIENTS.lock().unwrap();
        for c in clients.values_mut() {
            send(&mut c.out, BYE, &[]);
            let _ = c.out.shutdown(Shutdown::Both);
        }
        clients.clear();
    }
    for r in readers {
        let _ = r.join();
    }
}

// ---- guest --------------------------------------------------------------------------

fn guest_thread(room: Room) {
    set_status(&format!("Joining {}...", room.name));
    let addr = (room.address.as_str(), room.port).to_socket_addrs().ok().and_then(|mut a| a.find(|x| x.is_ipv4()));
    let stream = addr.and_then(|a| TcpStream::connect_timeout(&a, Duration::from_secs(5)).ok());
    let Some(mut s) = stream else {
        set_status(&format!("Could not reach {}", room.name));
        set_role(Role::None);
        return;
    };
    let _ = s.set_nodelay(true);
    let _ = s.set_read_timeout(Some(Duration::from_millis(200)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
    if let Ok(out) = s.try_clone() {
        *TO_HOST.lock().unwrap() = Some(out);
    }
    let (my_name, my_color, my_species) = {
        let g = shared();
        (g.my_name.clone(), g.my_color, g.my_species)
    };
    let mut hello = vec![my_color as u8, my_species as u8];
    hello.extend_from_slice(&saf::to_latin1(&my_name));
    send(&mut s, HELLO, &hello);
    let mut inbuf = Vec::new();
    let mut buf = [0u8; 4096];
    let mut rejected = false;
    let mut said_bye = false; // the host said goodbye (it left), rather than going silent
    'conn: while !STOP.load(Ordering::SeqCst) {
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => inbuf.extend_from_slice(&buf[..n]),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => continue,
            Err(_) => break,
        }
        loop {
            let (kind, body) = match next_frame(&mut inbuf) {
                Ok(Some(f)) => f,
                Ok(None) => break,
                Err(()) => break 'conn,
            };
            match kind {
                WELCOME => {
                    if let Some(&id) = body.first() {
                        MY_ID.store(id as i32, Ordering::SeqCst);
                    }
                    CONNECTED.store(true, Ordering::SeqCst);
                    set_status(&format!("In {}", room.name));
                }
                REJECT => {
                    rejected = true;
                    set_status(&saf::latin1(&body));
                    break 'conn;
                }
                ROSTER => {
                    let r = decode_roster(&body);
                    let me = MY_ID.load(Ordering::SeqCst);
                    let mut news = Vec::new();
                    {
                        let g = shared();
                        if !g.roster.is_empty() {
                            for p in &r {
                                if p.id != me && !g.roster.iter().any(|o| o.id == p.id) {
                                    news.push(format!("{} joined the room", p.name));
                                }
                            }
                            for o in &g.roster {
                                if !r.iter().any(|p| p.id == o.id) {
                                    news.push(format!("{} left the room", o.name));
                                }
                            }
                        }
                    }
                    for n in news {
                        event(&n);
                    }
                    let mut g = shared();
                    // Forget the fish of players who left.
                    g.remotes.retain(|id, _| r.iter().any(|p| p.id == *id));
                    g.roster = r;
                }
                ACTION => shared().actions.push_back(saf::latin1(&body)),
                SEA => shared().sea = Some(body),
                STATE => {
                    if body.len() == 1 + FishState::SIZE
                        && body[0] as i32 != MY_ID.load(Ordering::SeqCst)
                        && let Some(st) = FishState::from_bytes(&body[1..])
                    {
                        shared().remotes.insert(body[0] as i32, (st, Instant::now()));
                    }
                }
                BYE => {
                    said_bye = true;
                    break 'conn;
                }
                _ => {}
            }
        }
    }
    let was_in = CONNECTED.load(Ordering::SeqCst);
    let host = host_name();
    let last_roster = roster();
    CONNECTED.store(false, Ordering::SeqCst);
    *TO_HOST.lock().unwrap() = None;
    let _ = s.shutdown(Shutdown::Both);
    {
        let mut g = shared();
        g.remotes.clear();
        g.roster.clear();
    }
    let stopping = STOP.load(Ordering::SeqCst);
    // The host is gone (it left, or its game or PC did): the player who joined first takes
    // over, and the others join them.
    if !stopping && !rejected && was_in {
        // Gone silent without a goodbye: maybe it is this PC's connection that dropped, and
        // the host is still there. Then back to the same room, rather than splitting it.
        if !said_bye
            && let Some(addr) =
                (room.address.as_str(), room.port).to_socket_addrs().ok().and_then(|mut a| a.find(|x| x.is_ipv4()))
            && TcpStream::connect_timeout(&addr, Duration::from_millis(1500)).is_ok()
        {
            let line = format!("Lost the connection to {}; joining again", room.name);
            set_status(&line);
            event(&line);
            shared().migration = Some(Migration::Join(room.clone()));
            set_role(Role::None);
            return;
        }
        let me = MY_ID.load(Ordering::SeqCst);
        if let Some(next) = last_roster.iter().filter(|p| p.id != 0).min_by_key(|p| p.id) {
            let m = if next.id == me {
                Migration::Host
            } else {
                Migration::Join(Room {
                    name: format!("{}'s room", next.name),
                    address: if next.address.is_empty() || next.address == "127.0.0.1" {
                        room.address.clone()
                    } else {
                        next.address.clone()
                    },
                    port: TCP_PORT,
                    players: 0,
                    max: MAX_PLAYERS as i32,
                    racing: false,
                    version: VERSION,
                })
            };
            let line = if next.id == me {
                format!("{host} left: you take over the room")
            } else {
                format!("{host} left: {} takes over the room", next.name)
            };
            set_status(&line);
            event(&line);
            shared().migration = Some(m);
            set_role(Role::None);
            return;
        }
    }
    if !stopping && !rejected {
        let why = if was_in {
            if host.is_empty() { "The room was closed".to_string() } else { format!("{host} closed the room") }
        } else {
            format!("Could not join {}", room.name)
        };
        set_status(&why);
        event(&why);
    }
    if !stopping {
        set_role(Role::None);
    }
}

// ---- looking for rooms --------------------------------------------------------------

fn browse_thread(extra: String) {
    let Ok(us) = UdpSocket::bind(("0.0.0.0", 0)) else {
        set_status("Networking is not available");
        return;
    };
    let _ = us.set_broadcast(true);
    let _ = us.set_read_timeout(Some(Duration::from_millis(200)));
    set_status("Looking for rooms on your network...");
    let mut last_ask: Option<Instant> = None;
    let mut targets_at: Option<Instant> = None;
    let mut targets = Vec::new();
    let mut buf = [0u8; 512];
    while !STOP.load(Ordering::SeqCst) {
        if last_ask.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
            if targets.is_empty() || targets_at.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
                targets = query_targets(&extra);
                targets_at = Some(Instant::now());
            }
            last_ask = Some(Instant::now());
            for t in &targets {
                let _ = us.send_to(format!("{PREFIX}{}?", version()).as_bytes(), (*t, UDP_PORT));
            }
        }
        let Ok((n, from)) = us.recv_from(&mut buf) else { continue };
        let msg = saf::latin1(&buf[..n]);
        let Some(head) = msg.strip_prefix(PREFIX) else { continue };
        let f: Vec<&str> = head.split('|').collect();
        let Ok(their_version) = f[0].parse::<u32>() else { continue };
        if f.len() < 6 {
            continue;
        }
        let mut r = Room {
            name: f[1].to_string(),
            port: f[2].parse().unwrap_or(0),
            players: f[3].parse().unwrap_or(0),
            max: f[4].parse().unwrap_or(MAX_PLAYERS as i32),
            racing: f[5] == "1",
            address: from.ip().to_string(),
            version: their_version,
        };
        let mut g = shared();
        // The same room can answer on several addresses (this PC, the LAN, a VPN).
        if let Some(s) = g.rooms.iter_mut().find(|s| s.room.name == r.name && s.room.port == r.port) {
            if r.address == "127.0.0.1" {
                r.address = s.room.address.clone();
            }
            s.room = r;
            s.seen = Instant::now();
        } else {
            log!("found room: {} at {}", r.name, r.address);
            g.rooms.push(SeenRoom { room: r, seen: Instant::now() });
        }
    }
}

// ---- the game's side ----------------------------------------------------------------

fn launch(role: Role, name: &str, color: i32, species: i32) {
    stop();
    STOP.store(false, Ordering::SeqCst);
    set_role(role);
    MY_ID.store(-1, Ordering::SeqCst);
    RACING.store(false, Ordering::SeqCst);
    let mut g = shared();
    g.my_name = clean_name(name);
    g.my_color = if (0..COLORS).contains(&color) { color } else { 0 };
    g.my_species = if (0..SPECIES).contains(&species) { species } else { 0 };
    g.roster.clear();
    g.actions.clear();
    g.events.clear();
    g.remotes.clear();
    g.sea = None;
    g.rooms.clear();
}

fn spawn(f: impl FnOnce() + Send + 'static) {
    *THREAD.lock().unwrap() = Some(std::thread::spawn(f));
}

pub fn host_start(name: &str, color: i32, species: i32) {
    launch(Role::Host, name, color, species);
    {
        let mut g = shared();
        g.room_name = format!("{}'s room", g.my_name);
    }
    spawn(host_thread);
}

/// Host: the rooms list shows the room as racing.
pub fn set_racing(racing: bool) {
    RACING.store(racing, Ordering::SeqCst);
}

pub fn browse_start(name: &str, color: i32, species: i32, extra: &str) {
    launch(Role::Browsing, name, color, species);
    let extra = extra.to_string();
    spawn(move || browse_thread(extra));
}

/// Rooms answering right now, in the order they were found.
pub fn rooms() -> Vec<Room> {
    shared().rooms.iter().filter(|s| s.seen.elapsed() < Duration::from_millis(3500)).map(|s| s.room.clone()).collect()
}

pub fn join_room(room: &Room) {
    let (name, color, species) = {
        let g = shared();
        (g.my_name.clone(), g.my_color, g.my_species)
    };
    launch(Role::Guest, &name, color, species);
    shared().room_name = room.name.clone();
    let room = room.clone();
    spawn(move || guest_thread(room));
}

/// A new name, fish colour or species while in a room: the host puts it in the player list
/// everyone gets (and the room is renamed when it is the host's).
pub fn set_profile(name: &str, color: i32, species: i32) {
    {
        let mut g = shared();
        g.my_name = clean_name(name);
        g.my_color = if (0..COLORS).contains(&color) { color } else { 0 };
        g.my_species = if (0..SPECIES).contains(&species) { species } else { 0 };
    }
    match role() {
        Role::Host => {
            {
                let mut g = shared();
                g.room_name = format!("{}'s room", g.my_name);
            }
            publish_roster();
        }
        Role::Guest => {
            let (name, color, species) = {
                let g = shared();
                (g.my_name.clone(), g.my_color, g.my_species)
            };
            let mut body = vec![color as u8, species as u8];
            body.extend(saf::to_latin1(&name));
            if let Some(s) = TO_HOST.lock().unwrap().as_mut() {
                send(s, PROFILE, &body);
            }
        }
        _ => {}
    }
}

pub fn set_ready(ready: bool) {
    if let Some(s) = TO_HOST.lock().unwrap().as_mut() {
        send(s, if ready { READY } else { UNREADY }, &[]);
    }
}

/// Leave the room (or close it, or stop looking).
pub fn stop() {
    let Some(t) = THREAD.lock().unwrap().take() else { return };
    let active = role() != Role::None;
    STOP.store(true, Ordering::SeqCst);
    if let Some(mut s) = TO_HOST.lock().unwrap().take() {
        send(&mut s, BYE, &[]);
        let _ = s.shutdown(Shutdown::Both);
    }
    let _ = t.join();
    set_role(Role::None);
    CONNECTED.store(false, Ordering::SeqCst);
    MY_ID.store(-1, Ordering::SeqCst);
    {
        let mut g = shared();
        g.roster.clear();
        g.remotes.clear();
    }
    if active {
        set_status("Not connected");
    }
}

/// For tests (FFMOD_DROP_AT): drop this player's connection to the host, as a network blip
/// would (no goodbye said).
pub fn drop_connection() {
    if let Some(s) = TO_HOST.lock().unwrap().as_ref() {
        let _ = s.shutdown(Shutdown::Both);
    }
}

/// The game is closing: let the network thread go without waiting.
pub fn shutdown() {
    STOP.store(true, Ordering::SeqCst);
    if let Ok(mut g) = TO_HOST.try_lock()
        && let Some(s) = g.take()
    {
        let _ = s.shutdown(Shutdown::Both);
    }
}

pub fn role() -> Role {
    match ROLE.load(Ordering::SeqCst) {
        HOST => Role::Host,
        GUEST => Role::Guest,
        BROWSING => Role::Browsing,
        _ => Role::None,
    }
}

/// Host: the room is open; guest: in the room.
pub fn connected() -> bool {
    CONNECTED.load(Ordering::SeqCst)
}

pub fn my_id() -> i32 {
    MY_ID.load(Ordering::SeqCst)
}

/// One line for the screen.
pub fn status() -> String {
    let s = shared().status.clone();
    if s.is_empty() { "Not connected".into() } else { s }
}

pub fn host_name() -> String {
    shared().roster.first().map(|p| p.name.clone()).unwrap_or_default()
}

/// Everyone in the room, the host first.
pub fn roster() -> Vec<Player> {
    shared().roster.clone()
}

/// "Ann joined the room" and the like.
pub fn pop_event() -> Option<String> {
    shared().events.pop_front()
}

/// Host: to everyone; guest: to the host, who passes it on.
pub fn send_action(action: &str) {
    let body = saf::to_latin1(action);
    if role() == Role::Host {
        send_to_clients(&mut CLIENTS.lock().unwrap(), ACTION, &body, -1);
    } else if let Some(s) = TO_HOST.lock().unwrap().as_mut() {
        send(s, ACTION, &body);
    }
}

/// Actions another player asked this game to run.
pub fn pop_action() -> Option<String> {
    shared().actions.pop_front()
}

/// Host: the fish in its sea, to every player.
pub fn send_sea(body: &[u8]) {
    if role() == Role::Host {
        send_to_clients(&mut CLIENTS.lock().unwrap(), SEA, body, -1);
    }
}

/// Player: the host's sea, once (None until a new one arrives).
pub fn take_sea() -> Option<Vec<u8>> {
    shared().sea.take()
}

pub fn send_state(st: &FishState) {
    let id = my_id();
    if id < 0 {
        return;
    }
    let mut body = vec![id as u8];
    body.extend_from_slice(&st.to_bytes());
    if role() == Role::Host {
        send_to_clients(&mut CLIENTS.lock().unwrap(), STATE, &body, -1);
    } else if let Some(s) = TO_HOST.lock().unwrap().as_mut() {
        send(s, STATE, &body);
    }
}

pub fn remotes() -> Vec<RemoteFish> {
    let me = my_id();
    let g = shared();
    g.remotes
        .iter()
        .filter(|(id, _)| **id != me)
        .map(|(&id, (st, t))| {
            let p = g.roster.iter().find(|p| p.id == id);
            RemoteFish {
                id,
                name: p.map_or_else(|| format!("Player {}", id + 1), |p| p.name.clone()),
                color: p.map_or(0, |p| p.color),
                species: p.map_or(0, |p| p.species),
                state: *st,
                age_ms: t.elapsed().as_millis() as u32,
            }
        })
        .collect()
}
