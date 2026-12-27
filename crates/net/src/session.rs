//! The protocol, on top of [`Transport`]. See the crate's documentation for the idea.

use crate::{transport::*, wire::*};
use dumb_engine::*;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

const PROTOCOL: u16 = 1;
/// Values larger than this go through the reliable stream.
const BIG: usize = 900;
/// Messages per second that a client may send; also the largest burst.
const MESSAGES: f32 = 120.0;
/// How many texts a client may introduce: each distinct one stays in memory.
const TEXTS: usize = 4096;
/// Seconds a new connection has to introduce itself.
const HELLO: f32 = 5.0;
/// How far behind other machines' entities are shown, in state packets.
const DELAY: f32 = 2.0;

mod kind {
    pub const HELLO: u8 = 1;
    pub const WELCOME: u8 = 2;
    pub const JOINED: u8 = 3;
    pub const LEFT: u8 = 4;
    pub const SPAWN: u8 = 5;
    pub const DESPAWN: u8 = 6;
    pub const REMOVE: u8 = 7;
    pub const SYNCED: u8 = 8;
    pub const SCENE: u8 = 9;
    pub const MESSAGE: u8 = 10;
    pub const STATE: u8 = 11;
    pub const ACK: u8 = 12;
}

/// A component as others know it.
struct Value {
    raw: Box<[u8]>,
    wire: Vec<u8>,
    /// When it last changed.
    tick: u32,
}
struct Item {
    entity: Entity,
    /// By position in the component table.
    values: BTreeMap<u16, Value>,
    owner: Peer,
    /// Where it is in the scene, as bytes: see `origin`.
    origin: Vec<u8>,
    motion: Motion,
}

/// Past positions of an entity that another machine simulates.
#[derive(Default)]
struct Motion(VecDeque<(f32, Transform)>);
impl Motion {
    fn push(&mut self, tick: f32, t: Transform) {
        // Nothing is sent while something stands still. Without this it would seem to have moved slowly
        // all that time.
        if let Some(&(at, last)) = self.0.back()
            && tick - at > 3.0
        {
            self.0.push_back((tick - 1.0, last));
        }
        self.0.push_back((tick, t));
        if self.0.len() > 16 {
            self.0.pop_front();
        }
    }
    fn at(&mut self, tick: f32) -> Option<Transform> {
        while self.0.len() > 1 && self.0[1].0 <= tick {
            self.0.pop_front();
        }
        let (a, from) = *self.0.front()?;
        let Some(&(b, to)) = self.0.get(1) else { return Some(from) };
        let k = ((tick - a) / (b - a).max(1e-3)).clamp(0.0, 1.0);
        Some(Transform {
            position: from.position.lerp(to.position, k),
            rotation: from.rotation.slerp(to.rotation, k),
            scale: from.scale.lerp(to.scale, k),
        })
    }
}

#[derive(Clone, Copy, Default)]
struct Sent {
    /// The newest value that has certainly arrived.
    acked: u32,
    /// The value that was sent last, and when.
    value: u32,
    at: u32,
}

/// The other end of a connection.
#[derive(Default)]
struct Link {
    /// Set once it has introduced itself and was let in.
    peer: Option<Peer>,
    waited: f32,
    /// Entities it was told about.
    known: HashSet<u32>,
    sent: HashMap<(u32, u16), Sent>,
    /// Datagrams on their way: number, time, contents as (entity, component, tick of the value).
    flights: VecDeque<(u32, u32, Vec<(u32, u16, u32)>)>,
    next_seq: u32,
    /// Round trip, in ticks.
    trip: f32,
    /// The newest datagram received, and whether the 64 before it were.
    newest: u32,
    mask: u64,
    must_ack: bool,
    /// Ticks of the values received.
    applied: HashMap<(u32, u16), u32>,
    /// The sender's clock, estimated.
    clock: Option<f32>,
    messages: f32,
    texts: HashSet<u64>,
}

pub struct Session {
    transport: Transport,
    /// `None` on clients.
    config: Option<HostConfig>,
    secret: [u8; SECRET],
    links: BTreeMap<u32, Link>,
    items: BTreeMap<u32, Item>,
    ids: HashMap<Entity, u32>,
    next_id: u32,
    next_peer: Peer,
    /// The components both sides know, as numbers in this world. The host decides on the order.
    table: Vec<Option<u16>>,
    index: HashMap<u16, u16>,
    /// Which of them owners write.
    writable: HashSet<u16>,
    transform: Option<u16>,
    scene: String,
    rate: f32,
    tick: u32,
    since: f32,
    /// References to entities that are not known yet: (its number, entity, component, offset).
    dangling: Vec<(u32, Entity, u16, usize)>,
    synced: bool,
    warned: bool,
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (a, b)| d | (a ^ b)) == 0 // takes the same time wherever they differ
}
fn text_hash(s: &[u8]) -> u64 {
    std::hash::BuildHasher::hash_one(&std::hash::BuildHasherDefault::<std::hash::DefaultHasher>::default(), s)
}

impl Session {
    pub fn host(w: &World, transport: Transport, config: HostConfig, secret: [u8; SECRET]) -> Session {
        let mut s = Session::join(transport, secret);
        s.rate = config.rate.clamp(1, 120) as f32;
        s.config = Some(config);
        s.synced = true;
        s.scene = w.resource::<CurrentScene>().map_or(String::new(), |c| c.path.clone());
        s
    }
    pub fn join(transport: Transport, secret: [u8; SECRET]) -> Session {
        Session {
            transport, config: None, secret, links: BTreeMap::new(), items: BTreeMap::new(), ids: HashMap::new(), next_id: 1, next_peer: 1,
            table: vec![], index: HashMap::new(), writable: HashSet::new(), transform: None, scene: String::new(), rate: 30.0, tick: 1,
            since: 0.0, dangling: vec![], synced: false, warned: false,
        }
    }
    pub fn is_host(&self) -> bool {
        self.config.is_some()
    }

    fn reliable(&self, w: &mut World, link: u32, b: Vec<u8>) {
        w.net_mut().sent_bytes += b.len() as u64;
        let _ = self.transport.cmd.send(Cmd::Reliable(link, b));
    }
    /// To all players, except one.
    fn all(&self, w: &mut World, b: &[u8], but: Peer) {
        for (id, _) in self.links.iter().filter(|(_, l)| l.peer.is_some_and(|p| p != but)) {
            self.reliable(w, *id, b.to_vec());
        }
    }

    // ---- receiving -----------------------------------------------------------------------------

    /// An error ends the session.
    pub fn receive(&mut self, w: &mut World, dt: f32) -> Result<(), String> {
        while let Ok(e) = self.transport.event.try_recv() {
            match e {
                Event::Ready(t) => w.net_mut().ticket = t,
                Event::Failed(e) => return Err(e),
                Event::Opened(id) => {
                    self.links.insert(id, Link { messages: MESSAGES, trip: 4.0, ..Default::default() });
                    if !self.is_host() {
                        let mut b = vec![kind::HELLO];
                        b.extend(PROTOCOL.to_le_bytes());
                        b.extend(self.secret);
                        self.reliable(w, id, b);
                    }
                }
                Event::Reliable(id, b) | Event::Datagram(id, b) => {
                    w.net_mut().received_bytes += b.len() as u64;
                    // Removed while in use, so that its parts can be borrowed separately.
                    let Some(mut l) = self.links.remove(&id) else { continue };
                    let r = self.packet(w, id, &mut l, &mut Reader(&b));
                    let peer = l.peer;
                    self.links.insert(id, l);
                    if let Err(why) = r {
                        if !self.is_host() {
                            return Err(why);
                        }
                        w.log(Level::Warn, format!("network: disconnected player {}: {why}", peer.map_or("(new)".into(), |p| p.to_string())));
                        let _ = self.transport.cmd.send(Cmd::Close(id, why));
                        self.closed(w, id);
                    }
                }
                Event::Closed(_, why) if !self.is_host() => return Err(why),
                Event::Closed(id, _) => self.closed(w, id),
            }
        }
        let mut late = vec![];
        for (id, l) in &mut self.links {
            l.messages = (l.messages + dt * MESSAGES).min(MESSAGES);
            l.clock = l.clock.map(|c| c + dt * self.rate);
            l.waited += dt;
            if l.peer.is_none() && l.waited > HELLO {
                late.push(*id);
            }
        }
        if !self.is_host() {
            late.clear();
        }
        for id in late {
            let _ = self.transport.cmd.send(Cmd::Close(id, "no introduction".into()));
            self.links.remove(&id);
        }
        self.play_back(w);
        Ok(())
    }

    fn closed(&mut self, w: &mut World, id: u32) {
        let Some(peer) = self.links.remove(&id).and_then(|l| l.peer) else { return };
        let mut b = vec![kind::LEFT];
        b.u32(peer);
        self.all(w, &b, peer);
        let n = w.net_mut();
        n.peers.retain(|p| *p != peer);
        n.left.push(peer);
        // What it owned goes with it.
        let own: Vec<Entity> = self.items.values().filter(|i| i.owner == peer).map(|i| i.entity).collect();
        own.into_iter().for_each(|e| w.despawn_tree(e));
    }

    fn packet(&mut self, w: &mut World, id: u32, l: &mut Link, r: &mut Reader) -> Result<(), String> {
        let bad = |_: Bad| "received damaged data".to_string();
        let k = r.u8().map_err(bad)?;
        let host = self.is_host();
        match (k, l.peer) {
            (kind::HELLO, None) if host => self.hello(w, id, l, r)?,
            (kind::WELCOME, None) if !host => self.welcome(w, l, r).map_err(bad)?,
            (kind::STATE, Some(_)) => self.state(w, l, r).map_err(bad)?,
            (kind::ACK, Some(_)) => self.ack(l, r).map_err(bad)?,
            (kind::MESSAGE, Some(from)) => self.message(w, l, r, from)?,
            // A datagram can overtake the introduction.
            (kind::STATE | kind::ACK, None) => {}
            (_, Some(_)) if !host => self.from_host(w, k, l, r).map_err(bad)?,
            _ => return Err("received something unexpected".into()),
        }
        Ok(())
    }

    /// A new player.
    fn hello(&mut self, w: &mut World, id: u32, l: &mut Link, r: &mut Reader) -> Result<(), String> {
        let bad = |_| "received damaged data".to_string();
        if r.u16().map_err(bad)? != PROTOCOL {
            return Err("this is another version of the game".into());
        }
        if !same(r.take(SECRET).map_err(bad)?, &self.secret) {
            return Err("the ticket is no longer valid".into());
        }
        if w.net().peers.len() as u32 >= self.config.as_ref().unwrap().max_players {
            return Err("the game is full".into());
        }
        let peer = self.next_peer;
        self.next_peer += 1;
        l.peer = Some(peer);
        self.collect(w); // so that everything has a number
        let mut b = vec![kind::WELCOME];
        b.u32(peer);
        b.push(self.rate as u8);
        b.bytes(self.scene.as_bytes());
        b.var(self.table.len() as u32);
        for (i, c) in self.table.iter().enumerate() {
            let info = w.info(c.unwrap());
            b.bytes(info.name.as_bytes());
            b.u32(schema(info));
            b.push(self.writable.contains(&(i as u16)) as u8);
        }
        let others = w.net().peers.clone();
        b.var(others.len() as u32);
        others.iter().for_each(|p| b.u32(*p));
        self.reliable(w, id, b);
        let mut joined = vec![kind::JOINED];
        joined.u32(peer);
        self.all(w, &joined, peer);
        let n = w.net_mut();
        n.peers.push(peer);
        n.joined.push(peer);
        self.introduce(w, id, l);
        Ok(())
    }

    /// Sends all entities in full.
    fn introduce(&self, w: &mut World, id: u32, l: &mut Link) {
        for net in self.items.keys() {
            self.spawn_on(w, id, l, *net);
        }
        self.reliable(w, id, vec![kind::SYNCED]);
    }
    fn spawn_on(&self, w: &mut World, id: u32, l: &mut Link, net: u32) {
        let i = &self.items[&net];
        let mut b = vec![kind::SPAWN];
        b.var(net);
        b.u32(self.tick);
        b.bytes(&i.origin);
        b.var(i.values.len() as u32);
        for (c, v) in &i.values {
            b.var(*c as u32);
            b.bytes(&v.wire);
            l.sent.insert((net, *c), Sent { acked: v.tick, value: v.tick, at: self.tick });
        }
        l.known.insert(net);
        self.reliable(w, id, b);
    }

    fn welcome(&mut self, w: &mut World, l: &mut Link, r: &mut Reader) -> Read<()> {
        let me = r.u32()?;
        self.rate = r.u8()?.clamp(1, 120) as f32;
        self.scene = r.str(1024)?.into();
        for i in 0..r.var()? {
            let (name, shape, writable) = (r.str(256)?, r.u32()?, r.u8()? != 0);
            let id = w.id_by_name(name).filter(|c| schema(w.info(*c)) == shape);
            if id.is_none() {
                w.log(Level::Warn, format!("network: component {name:?} is not the same here as on the host, so it stays as it is"));
            }
            self.know(w, i as u16, id, writable);
        }
        let mut peers = vec![HOST];
        for _ in 0..r.var()? {
            peers.push(r.u32()?);
        }
        l.peer = Some(HOST);
        let n = w.net_mut();
        (n.me, n.status) = (me, NetStatus::Client);
        n.joined.extend(&peers);
        n.peers = peers;
        if w.resource::<CurrentScene>().is_none_or(|c| c.path != self.scene) && !self.scene.is_empty() {
            let s = self.scene.clone();
            replace_scene(w, &s);
        }
        Ok(())
    }
    fn know(&mut self, w: &World, i: u16, id: Option<u16>, writable: bool) {
        self.table.push(id);
        if let Some(id) = id {
            self.index.insert(id, i);
            if writable {
                self.writable.insert(i);
            }
            if w.id_of::<Transform>() == Some(id) {
                self.transform = Some(i);
            }
        }
    }

    /// What only the host sends.
    fn from_host(&mut self, w: &mut World, k: u8, l: &mut Link, r: &mut Reader) -> Read<()> {
        match k {
            kind::JOINED => {
                let p = r.u32()?;
                w.net_mut().peers.push(p);
                w.net_mut().joined.push(p);
            }
            kind::LEFT => {
                let p = r.u32()?;
                w.net_mut().peers.retain(|o| *o != p);
                w.net_mut().left.push(p);
            }
            kind::SPAWN => self.spawned(w, l, r)?,
            kind::DESPAWN => {
                let net = r.var()?;
                if let Some(i) = self.items.remove(&net) {
                    self.ids.remove(&i.entity);
                    w.despawn_tree(i.entity);
                }
                l.applied.retain(|k, _| k.0 != net);
                l.sent.retain(|k, _| k.0 != net);
            }
            kind::REMOVE => {
                let (net, c, tick) = (r.var()?, r.var()? as u16, r.u32()?);
                let e = self.items.get(&net).map(|i| i.entity);
                if let (Some(e), Some(Some(id))) = (e, self.table.get(c as usize)) {
                    l.applied.insert((net, c), tick);
                    w.remove_id(e, *id);
                }
            }
            kind::SYNCED => {
                self.synced = true;
                // The host destroyed these before we came.
                let gone: Vec<Entity> = w.query::<Entity>().with::<Networked>().without::<NetId>().iter().collect();
                gone.into_iter().for_each(|e| w.despawn_tree(e));
            }
            kind::SCENE => {
                self.scene = r.str(1024)?.into();
                self.items.clear();
                self.ids.clear();
                self.dangling.clear();
                l.applied.clear();
                l.sent.clear();
                self.synced = false;
                let s = self.scene.clone();
                replace_scene(w, &s);
            }
            _ => return Err(Bad),
        }
        Ok(())
    }

    fn spawned(&mut self, w: &mut World, l: &mut Link, r: &mut Reader) -> Read<()> {
        let (net, tick) = (r.var()?, r.u32()?);
        let origin = r.bytes(1024)?;
        if self.items.contains_key(&net) {
            return Err(Bad);
        }
        // It may be in the scene that both have loaded.
        let here = self.from_origin(w, origin).filter(|e| w.has::<Networked>(*e) && !w.has::<NetId>(*e));
        let e = here.unwrap_or_else(|| w.spawn(()));
        w.insert(e, NetId { id: net });
        self.ids.insert(e, net);
        self.items.insert(net, Item { entity: e, values: BTreeMap::new(), owner: HOST, origin: vec![], motion: Motion::default() });
        let mut has = HashSet::new();
        for _ in 0..r.var()? {
            let c = r.var()? as u16;
            let b = r.bytes(MAX_FRAME)?;
            if let Some(Some(id)) = self.table.get(c as usize).copied() {
                let raw = self.read_value(w, e, id, b)?;
                w.insert_raw(e, id, &raw);
                has.insert(id);
            }
            l.applied.insert((net, c), tick);
        }
        for id in w.components_of(e) {
            if self.index.contains_key(&id) && !has.contains(&id) {
                w.remove_id(e, id); // the host has removed it
            }
        }
        if w.has::<SceneInstance>(e) {
            instantiate_scenes(w); // others may be inside of it
        }
        self.own(w, net);
        let mut i = 0;
        while i < self.dangling.len() {
            if self.dangling[i].0 == net {
                let (_, at, id, offset) = self.dangling.swap_remove(i);
                if let Some(b) = w.get_raw_mut(at, id) {
                    write_entity(&mut b[offset..], e);
                }
            } else {
                i += 1;
            }
        }
        Ok(())
    }

    /// Brings the owner up to date after `Networked` changed.
    fn own(&mut self, w: &mut World, net: u32) {
        let me = w.net().me;
        let Some(i) = self.items.get_mut(&net) else { return };
        i.owner = w.get::<Networked>(i.entity).map_or(HOST, |n| n.owner);
        let remote = i.owner != me && (!self.config.is_some() || w.net().peers.contains(&i.owner));
        if remote && !w.has::<Remote>(i.entity) {
            w.insert(i.entity, Remote {});
        } else if !remote && w.has::<Remote>(i.entity) {
            w.remove::<Remote>(i.entity);
            i.motion = Motion::default();
        }
    }

    /// Decodes a component and finds the entities it refers to.
    fn read_value(&mut self, w: &mut World, e: Entity, id: u16, b: &[u8]) -> Read<Box<[u8]>> {
        let info = w.info(id).clone();
        let (mut r, mut refs) = (Reader(b), vec![]);
        let mut raw = decode(w, &info, &mut r, &mut refs)?;
        if !r.0.is_empty() {
            return Err(Bad);
        }
        for (offset, net) in refs {
            if let Some(i) = self.items.get(&net) {
                write_entity(&mut raw[offset..], i.entity);
            } else if net != 0 && self.dangling.len() < 10_000 {
                self.dangling.push((net, e, id, offset));
            }
        }
        Ok(raw)
    }

    fn state(&mut self, w: &mut World, l: &mut Link, r: &mut Reader) -> Read<()> {
        let (seq, now) = (r.u32()?, r.u32()?);
        let (host, me) = (self.is_host(), w.net().me);
        let clock = l.clock.get_or_insert(now as f32);
        let off = now as f32 - *clock;
        *clock += if off.abs() > self.rate { off } else { off * 0.1 };
        let mut complete = true;
        while !r.0.is_empty() {
            let (net, c, age) = (r.var()?, r.var()? as u16, r.var()?);
            let b = r.bytes(MAX_FRAME)?;
            let tick = now.saturating_sub(age);
            let Some(i) = self.items.get(&net) else {
                // Its introduction is still on the way; or it is gone, and then nobody waits for this.
                complete = false;
                continue;
            };
            let (e, owner) = (i.entity, i.owner);
            let Some(Some(id)) = self.table.get(c as usize).copied() else { continue };
            let theirs = self.writable.contains(&c) && owner == if host { l.peer.unwrap() } else { me };
            if theirs != host || l.applied.get(&(net, c)).is_some_and(|t| *t >= tick) {
                continue; // not theirs to decide (perhaps no longer), or older than what we have
            }
            if host && w.info(id).fields.iter().any(|f| matches!(f.kind, FieldKind::Str | FieldKind::Asset)) {
                l.texts.insert(text_hash(b));
                if l.texts.len() > TEXTS {
                    return Err(Bad);
                }
            }
            let raw = self.read_value(w, e, id, b)?;
            l.applied.insert((net, c), tick);
            if !w.contains(e) {
                continue;
            }
            let i = self.items.get_mut(&net).unwrap();
            if Some(c) == self.transform && w.has::<Remote>(e) {
                // SAFETY: decoded with the layout of Transform, all of whose bit patterns are valid.
                i.motion.push(tick as f32, unsafe { std::ptr::read_unaligned(raw.as_ptr() as *const Transform) });
            } else {
                w.insert_raw(e, id, &raw);
            }
            if host {
                i.values.insert(c, Value { raw, wire: b.into(), tick: self.tick }); // for the others
            } else if w.id_of::<Networked>() == Some(id) {
                self.own(w, net);
            } else if w.id_of::<SceneInstance>() == Some(id) {
                instantiate_scenes(w);
            }
        }
        if seq != 0 && complete {
            if seq > l.newest {
                let by = seq - l.newest;
                l.mask = if by > 64 { 0 } else { l.mask.checked_shl(by).unwrap_or(0) | 1 << (by - 1) };
                l.newest = seq;
            } else if let Some(m) = 1u64.checked_shl((l.newest - seq).wrapping_sub(1)) {
                l.mask |= m;
            }
            l.must_ack = true;
        }
        Ok(())
    }

    fn ack(&mut self, l: &mut Link, r: &mut Reader) -> Read<()> {
        let (newest, mask) = (r.u32()?, r.u64()?);
        let arrived = |seq: u32| seq == newest || seq < newest && newest - seq <= 64 && mask & 1 << (newest - seq - 1) != 0;
        let mut i = 0;
        while i < l.flights.len() {
            if arrived(l.flights[i].0) {
                let (_, at, what) = l.flights.remove(i).unwrap();
                l.trip += ((self.tick - at) as f32 - l.trip) * 0.1;
                for (net, c, tick) in what {
                    if let Some(s) = l.sent.get_mut(&(net, c)) {
                        s.acked = s.acked.max(tick);
                    }
                }
            } else {
                i += 1;
            }
        }
        Ok(())
    }

    /// From a client: whom it is for (0 is everybody), name, data. From the host: whom it is from.
    fn message(&mut self, w: &mut World, l: &mut Link, r: &mut Reader, from: Peer) -> Result<(), String> {
        let bad = |_| "received damaged data".to_string();
        let (who, name, data) = (r.u32().map_err(bad)?, r.str(64).map_err(bad)?, r.bytes(MAX_MESSAGE).map_err(bad)?);
        let message = |from| NetMessage { from, name: name.into(), data: data.into() };
        let Some(c) = &self.config else {
            w.net_mut().received.push(message(who));
            return Ok(());
        };
        l.messages -= 1.0;
        if l.messages < 0.0 {
            return Err("too many messages".into());
        }
        let everybody = who == u32::MAX;
        if (everybody || who != HOST) && c.relay {
            let b = message_bytes(from, name, data);
            for (id, _) in self.links.iter().filter(|(_, o)| o.peer.is_some_and(|p| p != from && (everybody || p == who))) {
                self.reliable(w, *id, b.clone());
            }
        }
        if everybody || who == HOST {
            w.net_mut().received.push(message(from));
        }
        Ok(())
    }

    /// Moves what other machines simulate.
    fn play_back(&mut self, w: &mut World) {
        let clocks: HashMap<Peer, f32> = self.links.values().filter_map(|l| Some((l.peer?, l.clock?))).collect();
        for i in self.items.values_mut().filter(|i| !i.motion.0.is_empty()) {
            let from = if self.config.is_some() { i.owner } else { HOST };
            if let Some(t) = clocks.get(&from).and_then(|c| i.motion.at(c - DELAY))
                && w.get::<Transform>(i.entity).is_some_and(|o| *o != t)
            {
                w.insert(i.entity, t);
            }
        }
        if !self.is_host() {
            let trip = self.links.values().next().map_or(0.0, |l| l.trip);
            w.net_mut().ping = trip * 1000.0 / self.rate;
        }
    }

    // ---- where entities come from --------------------------------------------------------------

    /// Describes an entity by its place in the scene file, or in a placed scene that is networked itself.
    fn origin(&self, w: &World, e: Entity) -> Vec<u8> {
        let (root, path) = instance_of(w, e).unwrap_or((e, vec![]));
        let mut b = vec![];
        if let Some(i) = w.get::<SceneId>(root) {
            b.push(1);
            b.var(i.id);
        } else if let Some(net) = self.ids.get(&root).filter(|_| !path.is_empty()) {
            b.push(2);
            b.var(*net);
        } else {
            return b;
        }
        path.iter().for_each(|p| b.var(*p));
        b
    }
    fn from_origin(&self, w: &World, b: &[u8]) -> Option<Entity> {
        let mut r = Reader(b);
        let (k, id) = (r.u8().ok()?, r.var().ok()?);
        let mut at = match k {
            1 => w.query::<(Entity, &SceneId)>().without::<Generated>().iter().find(|(_, i)| i.id == id)?.0,
            _ => self.items.get(&id)?.entity,
        };
        while !r.0.is_empty() {
            let id = r.var().ok()?;
            at = w.query::<(Entity, &Generated)>().iter().find(|(_, g)| g.instance == at && g.source == id)?.0;
        }
        Some(at)
    }

    // ---- sending -------------------------------------------------------------------------------

    pub fn send(&mut self, w: &mut World, dt: f32) {
        for (to, name, data) in std::mem::take(&mut w.net_mut().outbox) {
            if self.is_host() {
                let b = message_bytes(HOST, &name, &data);
                for (id, _) in self.links.iter().filter(|(_, l)| l.peer.is_some_and(|p| to == To::All || to == To::Peer(p))) {
                    self.reliable(w, *id, b.clone());
                }
            } else {
                self.reliable(w, 0, message_bytes(if let To::Peer(p) = to { p } else { u32::MAX }, &name, &data));
            }
        }
        self.since += dt * self.rate;
        if self.since < 1.0 {
            return;
        }
        self.since = self.since.fract();
        self.tick += 1;
        if !self.is_host() && !self.synced {
            return;
        }
        self.collect(w);
        for (id, mut l) in std::mem::take(&mut self.links) {
            if l.peer.is_some() {
                self.send_state(w, id, &mut l);
            }
            self.links.insert(id, l);
        }
    }

    /// Finds out what changed in the world since the last time.
    fn collect(&mut self, w: &mut World) {
        let host = self.is_host();
        if host {
            self.table_of(w);
            let scene = w.resource::<CurrentScene>().map_or(String::new(), |c| c.path.clone());
            if scene != self.scene {
                self.scene = scene;
                self.items.clear();
                self.ids.clear();
                let mut b = vec![kind::SCENE];
                b.bytes(self.scene.as_bytes());
                self.all(w, &b, HOST);
                for l in self.links.values_mut() {
                    (l.known, l.sent) = Default::default();
                    l.applied.clear();
                }
                self.number(w);
                self.values(w);
                for (id, mut l) in std::mem::take(&mut self.links) {
                    if l.peer.is_some() {
                        self.introduce(w, id, &mut l);
                    }
                    self.links.insert(id, l);
                }
                return;
            }
            let gone: Vec<u32> = self.items.iter().filter(|(_, i)| !w.has::<Networked>(i.entity)).map(|(n, _)| *n).collect();
            for net in gone {
                let i = self.items.remove(&net).unwrap();
                self.ids.remove(&i.entity);
                w.remove::<NetId>(i.entity);
                w.remove::<Remote>(i.entity);
                let mut b = vec![kind::DESPAWN];
                b.var(net);
                self.all(w, &b, HOST);
                for l in self.links.values_mut() {
                    l.known.remove(&net);
                    l.sent.retain(|k, _| k.0 != net);
                    l.applied.retain(|k, _| k.0 != net);
                }
            }
            self.number(w);
        } else if !self.warned && w.query::<Entity>().with::<Networked>().without::<NetId>().iter().next().is_some() {
            self.warned = true;
            w.log(Level::Warn, "network: only the host can create networked entities; others see this one only here. Send the host a message instead");
        }
        self.values(w);
        if host {
            for (id, mut l) in std::mem::take(&mut self.links) {
                if l.peer.is_some() {
                    let new: Vec<u32> = self.items.keys().filter(|n| !l.known.contains(n)).copied().collect();
                    new.into_iter().for_each(|n| self.spawn_on(w, id, &mut l, n));
                }
                self.links.insert(id, l);
            }
        }
    }

    /// The host's components, once, when hosting begins.
    fn table_of(&mut self, w: &World) {
        if !self.table.is_empty() {
            return;
        }
        for c in 0..w.component_count() {
            let i = w.info(c);
            if !i.transient && !w.net().local.iter().any(|l| l == i.name) {
                let writable = w.net().owner_writes.iter().any(|o| o == i.name) && i.name != Networked::NAME;
                self.know(w, self.table.len() as u16, Some(c), writable);
            }
        }
    }

    /// Gives new entities their numbers.
    fn number(&mut self, w: &mut World) {
        let mut new: Vec<Entity> = w.query::<Entity>().with::<Networked>().without::<NetId>().iter().collect();
        // Placed scenes before what is in them.
        new.sort_by_cached_key(|e| instance_of(w, *e).map_or(0, |i| i.1.len()));
        for e in new {
            let net = self.next_id;
            self.next_id += 1;
            let origin = self.origin(w, e);
            self.ids.insert(e, net);
            w.insert(e, NetId { id: net });
            self.items.insert(net, Item { entity: e, values: BTreeMap::new(), owner: HOST, origin, motion: Motion::default() });
        }
    }

    /// Compares the components we decide on with what others know.
    fn values(&mut self, w: &mut World) {
        let (host, me) = (self.is_host(), w.net().me);
        let nets: Vec<u32> = self.items.keys().copied().collect();
        let mut removed = vec![];
        for net in nets {
            if host {
                self.own(w, net);
            }
            let ids = &self.ids;
            let i = self.items.get_mut(&net).unwrap();
            if !host && i.owner != me || !w.contains(i.entity) {
                continue;
            }
            let remote = w.has::<Remote>(i.entity);
            let has = w.components_of(i.entity);
            for id in &has {
                let Some(&c) = self.index.get(id) else { continue };
                let writable = self.writable.contains(&c);
                if if host { remote && writable } else { !writable } {
                    // The owner decides. Its first value comes from us, though.
                    if !host || i.values.contains_key(&c) {
                        continue;
                    }
                }
                let raw = w.get_raw(i.entity, *id).unwrap();
                if i.values.get(&c).is_none_or(|v| *v.raw != *raw) {
                    let wire = encode(w, w.info(*id), raw, &|e| ids.get(&e).copied().unwrap_or(0));
                    i.values.insert(c, Value { raw: raw.into(), wire, tick: self.tick });
                }
            }
            if host {
                i.values.retain(|c, _| {
                    let keep = has.contains(&self.table[*c as usize].unwrap());
                    if !keep {
                        removed.push((net, *c));
                    }
                    keep
                });
            }
        }
        for (net, c) in removed {
            let mut b = vec![kind::REMOVE];
            b.var(net);
            b.var(c as u32);
            b.u32(self.tick);
            self.all(w, &b, HOST);
        }
    }

    /// Sends what the other side does not have yet, the longest waiting first.
    fn send_state(&mut self, w: &mut World, id: u32, l: &mut Link) {
        let host = self.is_host();
        let resend = (l.trip * 1.5) as u32 + 2;
        let mut due: Vec<(u32, u32, u16)> = vec![];
        for (net, i) in &self.items {
            if host && !l.known.contains(net) {
                continue;
            }
            for (c, v) in &i.values {
                if host && Some(i.owner) == l.peer && self.writable.contains(c) {
                    continue; // it told us
                }
                let s = l.sent.get(&(*net, *c)).copied().unwrap_or_default();
                if s.acked < v.tick && (s.value < v.tick || self.tick - s.at > resend) {
                    due.push((s.at, *net, *c));
                }
            }
        }
        due.sort_unstable();
        let bandwidth = self.config.as_ref().map_or(256 * 1024, |c| c.bandwidth);
        let mut budget = (bandwidth as f32 / self.rate) as i64;
        let head = |seq: u32, tick: u32| {
            let mut b = vec![kind::STATE];
            b.u32(seq);
            b.u32(tick);
            b
        };
        let (mut b, mut what) = (head(l.next_seq + 1, self.tick), vec![]);
        let mut flush = |l: &mut Link, b: &mut Vec<u8>, what: &mut Vec<_>| {
            if !what.is_empty() {
                l.next_seq += 1;
                w.net_mut().sent_bytes += b.len() as u64;
                l.flights.push_back((l.next_seq, self.tick, std::mem::take(what)));
                if l.flights.len() > 512 {
                    l.flights.pop_front();
                }
                let _ = self.transport.cmd.send(Cmd::Datagram(id, std::mem::replace(b, head(l.next_seq + 1, self.tick))));
            }
        };
        for (_, net, c) in due {
            if budget <= 0 {
                break;
            }
            let v = &self.items[&net].values[&c];
            let s = l.sent.entry((net, c)).or_default();
            (s.value, s.at) = (v.tick, self.tick);
            let mut one = vec![];
            one.var(net);
            one.var(c as u32);
            one.var(self.tick - v.tick);
            one.bytes(&v.wire);
            budget -= one.len() as i64;
            if one.len() > BIG {
                s.acked = v.tick;
                let mut all = head(0, self.tick);
                all.extend(one);
                let _ = self.transport.cmd.send(Cmd::Reliable(id, all));
                continue;
            }
            if b.len() + one.len() > MAX_DATAGRAM {
                flush(l, &mut b, &mut what);
            }
            b.extend(one);
            what.push((net, c, v.tick));
        }
        flush(l, &mut b, &mut what);
        if std::mem::take(&mut l.must_ack) {
            let mut b = vec![kind::ACK];
            b.u32(l.newest);
            b.extend(l.mask.to_le_bytes());
            let _ = self.transport.cmd.send(Cmd::Datagram(id, b));
        }
    }
}

fn message_bytes(who: u32, name: &str, data: &[u8]) -> Vec<u8> {
    let mut b = vec![kind::MESSAGE];
    b.u32(who);
    b.bytes(name.as_bytes());
    b.bytes(data);
    b
}
