//! What games see of the network. The protocol itself is in the crate `dumb_net`, which builds that do
//! not use it leave out; here is only data, which it reads and fills in every frame.
//!
//! One machine hosts, the others join it with a ticket. The host decides what is true: entities with
//! [`Networked`] exist on all machines and have the same components there. A machine other than the host
//! can only move the entities it owns, and send messages.

use crate::*;

component! {
    /// Exists on every machine of a network game. Everything on this entity is kept the same as on the
    /// host. Children are only included if they have this too, or are part of a placed scene.
    pub struct Networked {
        /// Who simulates it: 0 for the host, otherwise a player's number.
        pub owner: u32 = 0,
    }
    /// The number that identifies a networked entity on all machines.
    transient pub struct NetId { pub id: u32 = 0 }
    /// Another machine simulates this entity. Physics here moves it around, but does not push it.
    transient pub struct Remote { }
}

/// A player's number. The host is 0.
pub type Peer = u32;
pub const HOST: Peer = 0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum NetStatus {
    #[default]
    Offline,
    Connecting,
    /// Hosting a game.
    Host,
    /// Playing on another machine's game.
    Client,
}

/// Whom a message is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum To {
    /// Everybody else.
    All,
    Peer(Peer),
}

#[derive(Clone, PartialEq, Debug)]
pub struct NetMessage {
    /// Certain: the host knows it from the connection, not from what the message says.
    pub from: Peer,
    pub name: String,
    /// Sent by a player's machine, so it can be anything. Check it before use.
    pub data: Vec<u8>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct HostConfig {
    /// UDP port. 0 picks a free one.
    pub port: u16,
    /// Besides the host.
    pub max_players: u32,
    /// Lets in anyone who knows the address and certificate, instead of only holders of the ticket.
    pub open: bool,
    /// Where to keep the certificate, so that tickets stay valid after a restart. Holds a private key.
    pub identity: Option<std::path::PathBuf>,
    /// How often the state is sent, per second.
    pub rate: u32,
    /// The most to send to each player, in bytes per second.
    pub bandwidth: u32,
    /// Whether players can send messages to each other. The host passes them on.
    pub relay: bool,
}
impl Default for HostConfig {
    fn default() -> Self {
        HostConfig { port: 7777, max_players: 16, open: false, identity: None, rate: 30, bandwidth: 128 * 1024, relay: true }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum NetCommand {
    Host(HostConfig),
    Join(String),
    Leave,
}

/// The state of the network, and what was received since the last frame.
#[derive(Debug, Default)]
pub struct Net {
    pub status: NetStatus,
    /// This machine's number.
    pub me: Peer,
    /// Everybody else in the game, including the host.
    pub peers: Vec<Peer>,
    /// Peers that arrived or left since the last frame.
    pub joined: Vec<Peer>,
    pub left: Vec<Peer>,
    pub received: Vec<NetMessage>,
    /// While hosting: what others need to join.
    pub ticket: String,
    /// Why the last connection failed or ended.
    pub error: String,
    /// Time to the host and back, in milliseconds.
    pub ping: f32,
    /// Bytes since the session began.
    pub sent_bytes: u64,
    pub received_bytes: u64,
    /// Names of the components that an entity's owner decides on instead of the host.
    pub owner_writes: Vec<String>,
    /// Names of components that are not sent, on top of those that are never saved either.
    pub local: Vec<String>,

    /// For `dumb_net`: what to do next.
    pub commands: Vec<NetCommand>,
    pub outbox: Vec<(To, String, Vec<u8>)>,
    /// Whether this build includes networking.
    pub available: bool,
}

/// The largest message that can be sent, in bytes.
pub const MAX_MESSAGE: usize = 60 * 1024;

pub trait NetExt {
    fn net(&self) -> &Net;
    fn net_mut(&mut self) -> &mut Net;
    /// Starts a game that others can join. The ticket is in [`Net::ticket`] once it is ready.
    fn host(&mut self, c: HostConfig);
    /// Joins a game with the ticket its host has.
    fn join(&mut self, ticket: &str);
    fn leave(&mut self);
    /// Sends a message that arrives for certain, and in order.
    fn send(&mut self, to: To, name: &str, data: &[u8]);
    /// Makes an entity networked and gives it to a player, along with the networked entities below it. Only
    /// the host can do this.
    fn set_owner(&mut self, e: Entity, owner: Peer);
    /// Whether this machine decides what happens: true for hosts, and when there is no network game.
    fn is_host(&self) -> bool;
    /// Whether this machine simulates an entity.
    fn is_mine(&self, e: Entity) -> bool;
}
impl NetExt for World {
    fn net(&self) -> &Net {
        static EMPTY: std::sync::OnceLock<Net> = std::sync::OnceLock::new();
        self.resource::<Net>().unwrap_or_else(|| EMPTY.get_or_init(Net::default))
    }
    fn net_mut(&mut self) -> &mut Net {
        if self.resource::<Net>().is_none() {
            self.insert_resource(Net::default());
        }
        self.resource_mut::<Net>().unwrap()
    }
    fn host(&mut self, c: HostConfig) {
        command(self, NetCommand::Host(c))
    }
    fn join(&mut self, ticket: &str) {
        command(self, NetCommand::Join(ticket.trim().into()))
    }
    fn leave(&mut self) {
        command(self, NetCommand::Leave)
    }
    fn send(&mut self, to: To, name: &str, data: &[u8]) {
        if name.len() > 64 || data.len() > MAX_MESSAGE {
            return self.log(Level::Error, format!("message {name:?} is too large to send"));
        }
        let n = self.net_mut();
        if n.status == NetStatus::Host || n.status == NetStatus::Client {
            n.outbox.push((to, name.into(), data.into()));
        }
    }
    fn set_owner(&mut self, e: Entity, owner: Peer) {
        if !self.is_host() {
            return self.log(Level::Warn, "only the host can change who owns something");
        }
        self.insert(e, Networked { owner });
        let mut todo = self.children(e);
        while let Some(c) = todo.pop() {
            if self.has::<Networked>(c) {
                self.insert(c, Networked { owner });
            }
            todo.extend(self.children(c));
        }
    }
    fn is_host(&self) -> bool {
        !matches!(self.net().status, NetStatus::Client | NetStatus::Connecting)
    }
    fn is_mine(&self, e: Entity) -> bool {
        self.contains(e) && !self.has::<Remote>(e)
    }
}

fn command(w: &mut World, c: NetCommand) {
    if w.net().available {
        w.net_mut().commands.push(c);
    } else if c != NetCommand::Leave {
        w.net_mut().error = "this build has no networking; set net = true in the export preset".into();
        let e = w.net().error.clone();
        w.log(Level::Error, e);
    }
}

/// Values in messages of circuits, with their type.
impl Value {
    pub fn to_bytes(self, w: &World) -> Vec<u8> {
        let floats = |t: u8, f: &[f32]| std::iter::once(t).chain(f.iter().flat_map(|f| f.to_le_bytes())).collect();
        match self {
            Value::Nil | Value::Solid(_) => vec![0],
            Value::Bool(b) => vec![1, b as u8],
            Value::Int(i) => std::iter::once(2).chain(i.to_le_bytes()).collect(),
            Value::Float(f) => floats(3, &[f]),
            Value::Vec3(v) => floats(4, &v.to_array()),
            Value::Color(c) => floats(5, &c.0),
            Value::Quat(q) => floats(6, &q.to_array()),
            Value::Str(s) => std::iter::once(7).chain(w.str(s).bytes().take(MAX_MESSAGE - 1)).collect(),
            // The same entity has another handle on each machine.
            Value::Entity(e) => std::iter::once(8).chain(w.get::<NetId>(e).map_or(0, |n| n.id).to_le_bytes()).collect(),
        }
    }
    pub fn from_bytes(w: &mut World, b: &[u8]) -> Option<Value> {
        fn floats<const N: usize>(b: &[u8]) -> Option<[f32; N]> {
            let mut out = [0.0; N];
            if b.len() != N * 4 {
                return None;
            }
            b.chunks_exact(4).zip(&mut out).for_each(|(b, o)| *o = f32::from_le_bytes(b.try_into().unwrap()));
            out.iter().all(|f| f.is_finite()).then_some(out)
        }
        let (tag, b) = b.split_first()?;
        Some(match tag {
            0 => Value::Nil,
            1 => Value::Bool(*b.first()? != 0),
            2 => Value::Int(i32::from_le_bytes(b.try_into().ok()?)),
            3 => Value::Float(floats::<1>(b)?[0]),
            4 => Value::Vec3(Vec3::from_array(floats(b)?)),
            5 => Value::Color(Color(floats(b)?)),
            6 => Value::Quat(Some(Quat::from_array(floats(b)?)).filter(|q| q.length_squared() > 1e-6)?.normalize()),
            7 => Value::Str(std::str::from_utf8(b).ok().map(|s| w.intern(s))?),
            8 => {
                let id = u32::from_le_bytes(b.try_into().ok()?);
                Value::Entity(w.query::<(Entity, &NetId)>().iter().find(|(_, n)| n.id == id && id != 0).map_or(Entity::NONE, |n| n.0))
            }
            _ => return None,
        })
    }
}
