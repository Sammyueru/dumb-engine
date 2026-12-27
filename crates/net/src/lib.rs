//! Multiplayer. Games use it through `dumb_engine`'s [`Net`]; this crate does the work.
//!
//! The host is the authority. It gives every entity with [`Networked`] a number and sends its components
//! to everyone: once in full, over a reliable stream, and after that only components that changed, in
//! datagrams that may get lost. Each side acknowledges the datagrams that arrived, and a value is sent
//! again until it, or a newer one, has been. Late data is therefore never waited for: a lost position
//! does not hold back the ones after it.
//!
//! An entity's owner does the same in the other direction, for the few components listed in
//! [`Net::owner_writes`]. The host checks that the sender really is the owner.
//!
//! Positions of entities simulated elsewhere are played back a moment late, so that there are always two
//! of them to move smoothly between.

mod session;
pub mod transport;
pub mod wire;

use dumb_engine::*;
pub use session::Session;

/// What owners decide on by default.
const OWNER_WRITES: [&str; 3] = ["Transform", "Velocity", "Velocity2D"];

pub fn install(app: &mut App) {
    let n = app.world.net_mut();
    n.available = true;
    n.owner_writes = OWNER_WRITES.map(String::from).into();
    app.add_system(Stage::PreUpdate, "network in", receive);
    app.add_system(Stage::PostUpdate, "network out", send);
}

/// Ends the session, when play mode starts or stops.
pub fn reset(w: &mut World) {
    w.remove_resource::<Session>();
    let n = w.net_mut();
    let (owner_writes, local) = (std::mem::take(&mut n.owner_writes), std::mem::take(&mut n.local));
    *n = Net { available: true, owner_writes, local, ..Default::default() };
}

fn receive(w: &mut World) {
    let n = w.net_mut();
    n.joined.clear();
    n.left.clear();
    n.received.clear();
    for c in std::mem::take(&mut n.commands) {
        if w.resource::<Session>().is_some() {
            end(w, "");
        }
        let r = match c {
            NetCommand::Host(c) => transport::host(&c).map(|(t, secret)| Session::host(w, t, c, secret)),
            NetCommand::Join(t) => transport::Ticket::parse(&t).and_then(|t| Ok(Session::join(transport::join(&t)?, t.secret))),
            NetCommand::Leave => continue,
        };
        match r {
            Ok(s) => {
                let n = w.net_mut();
                (n.sent_bytes, n.received_bytes, n.ping) = (0, 0, 0.0);
                n.error.clear();
                n.outbox.clear();
                (n.status, n.me) = (if s.is_host() { NetStatus::Host } else { NetStatus::Connecting }, HOST);
                w.insert_resource(s);
            }
            Err(e) => end(w, &e),
        }
    }
    let dt = w.dt();
    if let Some(Err(e)) = w.with_resource::<Session, _>(|w, s| s.receive(w, dt)) {
        end(w, &e);
    }
}

fn send(w: &mut World) {
    let dt = w.dt();
    w.with_resource::<Session, _>(|w, s| s.send(w, dt));
}

/// Back to a game without network. Entities stay; what was simulated elsewhere now is here.
fn end(w: &mut World, why: &str) {
    w.remove_resource::<Session>();
    let es: Vec<Entity> = w.query::<Entity>().with::<NetId>().iter().collect();
    for e in es {
        w.remove::<NetId>(e);
        w.remove::<Remote>(e);
    }
    let n = w.net_mut();
    (n.status, n.me) = (NetStatus::Offline, HOST);
    n.left = std::mem::take(&mut n.peers);
    n.ticket.clear();
    n.error = why.into();
    if !why.is_empty() {
        w.log(Level::Warn, format!("network: {why}"));
    }
}
