//! Two worlds, once with a made-up network that loses and reorders datagrams, once over real QUIC.

use dumb_engine::*;
use dumb_net::{transport::*, *};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::*;

component! {
    struct Health { value: i32 = 100, target: Entity = Entity::NONE, title: Str = Str::EMPTY }
    struct Shield { left: f32 = 1.0 }
}

const SCENE: &str = "dumbscene 1\n@7\nName value=\"Door\"\nTransform position=1,0,0\nNetworked\nHealth value=5\n@8\nName value=\"Rock\"\nTransform\n@9\nName value=\"Car\"\nTransform\nNetworked\nSceneInstance scene=\"car.scene\"\n";
const CAR: &str = "dumbscene 1\n@1\nName value=\"Wheel\"\nTransform\nNetworked\n";

fn app() -> App {
    let mut a = App::new();
    install(&mut a);
    a.register::<Health>().register::<Shield>();
    a.world.insert_resource(AssetSource(std::sync::Arc::new(|p| match p {
        "main.scene" => Some(SCENE.into()),
        "car.scene" => Some(CAR.into()),
        "two.scene" => Some(SCENE.replace("Door", "Gate").into()),
        _ => None,
    })));
    a
}

/// Stands in for the network: moves what each side sends to the other.
struct Wire {
    cmds: Vec<UnboundedReceiver<Cmd>>,
    events: Vec<Sender<Event>>,
    held: Vec<(usize, Event)>,
    random: u32,
    loss: u32,
    /// Sent to clients and by them.
    bytes: [usize; 2],
}
impl Wire {
    fn chance(&mut self, percent: u32) -> bool {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        self.random % 100 < percent
    }
    fn run(&mut self) {
        for (to, e) in std::mem::take(&mut self.held) {
            let _ = self.events[to].try_send(e);
        }
        for from in 0..2 {
            while let Ok(c) = self.cmds[from].try_recv() {
                // The host knows the client as connection 1, the client the host as 0.
                let (to, id) = (1 - from, from as u32);
                match c {
                    Cmd::Reliable(_, b) => {
                        self.bytes[from] += b.len();
                        let _ = self.events[to].try_send(Event::Reliable(id, b));
                    }
                    Cmd::Datagram(_, b) => {
                        assert!(b.len() <= MAX_DATAGRAM);
                        self.bytes[from] += b.len();
                        if self.chance(self.loss) {
                            continue;
                        }
                        if self.chance(self.loss) {
                            self.held.push((to, Event::Datagram(id, b)));
                        } else {
                            let _ = self.events[to].try_send(Event::Datagram(id, b));
                        }
                    }
                    Cmd::Close(_, why) => _ = self.events[to].try_send(Event::Closed(id, why)),
                }
            }
        }
    }
}

struct Pair {
    host: App,
    client: App,
    wire: Wire,
}
impl Pair {
    fn new(loss: u32, config: HostConfig, secret: [u8; SECRET]) -> Pair {
        let (mut host, mut client) = (app(), app());
        replace_scene(&mut host.world, "main.scene");
        let end = || {
            let ((cmd, cmds), (events, event)) = (unbounded_channel(), channel(100_000));
            (Transport { cmd, event }, cmds, events)
        };
        let ((a, ca, ea), (b, cb, eb)) = (end(), end());
        ea.try_send(Event::Opened(1)).unwrap();
        eb.try_send(Event::Opened(0)).unwrap();
        let s = Session::host(&host.world, a, config, [7; SECRET]);
        host.world.insert_resource(s);
        host.world.net_mut().status = NetStatus::Host;
        client.world.insert_resource(Session::join(b, secret));
        client.world.net_mut().status = NetStatus::Connecting;
        Pair { host, client, wire: Wire { cmds: vec![ca, cb], events: vec![ea, eb], held: vec![], random: 12345, loss, bytes: [0; 2] } }
    }
    fn steps(&mut self, n: usize) {
        for _ in 0..n {
            self.wire.run();
            self.host.update(1.0 / 60.0, true);
            self.client.update(1.0 / 60.0, true);
        }
    }
}
fn joined(loss: u32) -> Pair {
    let mut p = Pair::new(loss, HostConfig::default(), [7; SECRET]);
    p.steps(20);
    assert_eq!(p.client.world.net().status, NetStatus::Client);
    p
}
fn twin(a: &World, e: Entity, b: &World) -> Option<Entity> {
    let id = a.get::<NetId>(e)?.id;
    b.query::<(Entity, &NetId)>().iter().find(|(_, n)| n.id == id).map(|x| x.0)
}

#[test]
fn joining_matches_the_scene() {
    let mut p = Pair::new(0, HostConfig::default(), [7; SECRET]);
    let door = p.host.world.find("Door").unwrap();
    p.host.world.get_mut::<Health>(door).unwrap().value = 42;
    let car = p.host.world.find("Car").unwrap();
    p.host.world.despawn_tree(car);
    p.steps(20);
    let (h, c) = (&p.host.world, &p.client.world);
    assert_eq!((c.net().me, &c.net().peers[..], &h.net().peers[..]), (1, &[0][..], &[1][..]));
    assert_eq!(c.resource::<CurrentScene>().unwrap().path, "main.scene", "the client loads the host's scene");
    let d = c.find("Door").unwrap();
    assert_eq!(c.get::<Health>(d).unwrap().value, 42);
    assert_eq!(twin(h, door, c), Some(d), "the entity in the scene is used, not a second one");
    assert!(c.has::<Remote>(d) && !h.has::<Remote>(door));
    assert!(c.find("Car").is_none(), "what the host destroyed before is gone");
    assert!(c.find("Rock").is_some());
    assert_eq!(c.query::<&Networked>().count(), 1);
}

#[test]
fn placed_scenes_are_not_doubled() {
    let mut p = joined(0);
    let wheels = |w: &World| w.query::<(Entity, &Name)>().iter().filter(|(_, n)| w.str(n.value) == "Wheel").count();
    assert_eq!((wheels(&p.host.world), wheels(&p.client.world)), (1, 1));
    // One made while playing brings its contents along.
    let car = p.host.world.instantiate("car.scene", Transform::at(4.0, 0.0, 0.0));
    p.host.world.set_owner(car, 1);
    p.steps(20);
    assert_eq!((wheels(&p.host.world), wheels(&p.client.world)), (2, 2));
    let there = twin(&p.host.world, car, &p.client.world).unwrap();
    let wheel = p.client.world.children(there)[0];
    assert_eq!(twin(&p.client.world, wheel, &p.host.world), Some(p.host.world.children(car)[0]));
    assert!(p.client.world.is_mine(there) && p.client.world.is_mine(wheel));
    p.client.world.get_mut::<Transform>(wheel).unwrap().position.y = 2.0;
    p.steps(20);
    assert_eq!(p.host.world.get::<Transform>(p.host.world.children(car)[0]).unwrap().position.y, 2.0);
}

#[test]
fn everything_arrives_despite_loss() {
    let mut p = joined(30);
    let title = p.host.world.intern("Boss");
    let es: Vec<Entity> = (0..200).map(|i| p.host.world.spawn((Transform::at(i as f32, 0.0, 0.0), Networked::default(), Health { value: i, title, ..Default::default() }))).collect();
    for f in 0..60 {
        for (i, e) in es.iter().enumerate() {
            p.host.world.get_mut::<Transform>(*e).unwrap().position.y = f as f32 * 0.1 + i as f32;
            p.host.world.get_mut::<Health>(*e).unwrap().value += 1;
        }
        p.steps(1);
    }
    p.host.world.get_mut::<Health>(es[3]).unwrap().target = es[4];
    p.host.world.insert(es[5], Shield { left: 0.5 });
    p.host.world.remove::<Health>(es[6]);
    p.host.world.despawn(es[7]);
    p.steps(120);
    let (h, c) = (&p.host.world, &p.client.world);
    for (i, e) in es.iter().enumerate().filter(|(i, _)| *i != 7) {
        let t = twin(h, *e, c).unwrap();
        let (a, b) = (h.get::<Transform>(*e).unwrap(), c.get::<Transform>(t).unwrap());
        assert!(a.position.abs_diff_eq(b.position, 1e-4), "{i}: {} {}", a.position, b.position);
        assert_eq!(h.get::<Health>(*e).map(|h| h.value), c.get::<Health>(t).map(|h| h.value), "{i}");
    }
    let at = |i: usize| twin(h, es[i], c);
    assert_eq!(c.get::<Health>(at(3).unwrap()).unwrap().target, at(4).unwrap());
    assert_eq!(c.str(c.get::<Health>(at(0).unwrap()).unwrap().title), "Boss");
    assert_eq!(c.get::<Shield>(at(5).unwrap()).unwrap().left, 0.5);
    assert_eq!(c.query::<&NetId>().count(), h.query::<&NetId>().count());
    // Nothing changes any more, so nothing but the odd acknowledgement is sent.
    let before = p.wire.bytes;
    p.steps(120);
    assert!(p.wire.bytes[0] - before[0] < 200 && p.wire.bytes[1] - before[1] < 200, "{before:?} {:?}", p.wire.bytes);
}

#[test]
fn movement_is_smooth() {
    let mut p = joined(10);
    let e = p.host.world.spawn((Transform::default(), Networked::default()));
    p.steps(60);
    let (mut last, mut worst) = (None, 0.0f32);
    for f in 0..240 {
        p.host.world.get_mut::<Transform>(e).unwrap().position.x = f as f32 / 60.0;
        p.steps(1);
        let x = p.client.world.get::<Transform>(twin(&p.host.world, e, &p.client.world).unwrap()).unwrap().position.x;
        if let Some(l) = last.filter(|_| f > 60) {
            assert!(x >= l, "never backwards");
            worst = worst.max(x - l);
        }
        last = Some(x);
    }
    let behind = 239.0 / 60.0 - last.unwrap();
    assert!(behind < 0.2, "{behind} s behind");
    assert!(worst < 4.0 / 60.0, "steps of at most {worst} at a speed of {}", 1.0 / 60.0);
}

#[test]
fn owners_move_their_entities_and_nothing_else() {
    let mut p = joined(10);
    let mine = p.host.world.spawn((Transform::default(), Networked { owner: 1 }, Health::default()));
    let other = p.host.world.spawn((Transform::default(), Networked { owner: 0 }, Health::default()));
    p.steps(30);
    let (m, o) = (twin(&p.host.world, mine, &p.client.world).unwrap(), twin(&p.host.world, other, &p.client.world).unwrap());
    assert!(p.client.world.is_mine(m) && !p.client.world.is_mine(o) && !p.host.world.is_mine(mine));
    for e in [m, o] {
        p.client.world.get_mut::<Transform>(e).unwrap().position = vec3(3.0, 4.0, 5.0);
        p.client.world.get_mut::<Health>(e).unwrap().value = 9999;
    }
    p.steps(60);
    let h = &p.host.world;
    assert_eq!(h.get::<Transform>(mine).unwrap().position, vec3(3.0, 4.0, 5.0));
    assert_eq!(h.get::<Transform>(other).unwrap().position, Vec3::ZERO);
    assert_eq!((h.get::<Health>(mine).unwrap().value, h.get::<Health>(other).unwrap().value), (100, 100), "health is up to the host");
    // Taken away again.
    p.host.world.insert(mine, Networked { owner: 0 });
    p.steps(30);
    assert!(p.host.world.is_mine(mine) && !p.client.world.is_mine(m));
    p.client.world.get_mut::<Transform>(m).unwrap().position = Vec3::ZERO;
    p.steps(30);
    assert_eq!(p.host.world.get::<Transform>(mine).unwrap().position, vec3(3.0, 4.0, 5.0));
    // An owner that leaves takes its entities along.
    p.host.world.insert(mine, Networked { owner: 1 });
    p.steps(10);
    p.wire.events[0].try_send(Event::Closed(1, "bye".into())).unwrap();
    p.host.update(1.0 / 60.0, true);
    assert_eq!(p.host.world.net().left, [1]);
    assert!(!p.host.world.contains(mine) && p.host.world.contains(other));
}

#[test]
fn messages_and_scene_changes() {
    let mut p = joined(0);
    p.client.world.send(To::Peer(HOST), "hi", b"there");
    p.client.world.send(To::All, "shout", b"");
    p.wire.run();
    p.client.update(1.0 / 60.0, true);
    p.wire.run();
    p.host.update(1.0 / 60.0, true);
    let got: Vec<_> = p.host.world.net().received.iter().map(|m| (m.from, m.name.as_str(), &m.data[..])).collect();
    assert_eq!(got, [(1, "hi", &b"there"[..]), (1, "shout", b"")]);

    p.host.world.change_scene("two.scene");
    p.steps(20);
    let (h, c) = (&p.host.world, &p.client.world);
    assert!(c.find("Gate").is_some() && c.find("Door").is_none());
    assert_eq!(twin(h, h.find("Gate").unwrap(), c), c.find("Gate"));
    assert_eq!(c.query::<&NetId>().count(), 3);
}

#[test]
fn strangers_stay_out() {
    let mut p = Pair::new(0, HostConfig::default(), [8; SECRET]);
    p.steps(5);
    assert_eq!((p.client.world.net().status, p.client.world.net().error.as_str()), (NetStatus::Offline, "the ticket is no longer valid"));
    assert!(p.host.world.net().peers.is_empty());
    let mut p = Pair::new(0, HostConfig { max_players: 0, ..Default::default() }, [7; SECRET]);
    p.steps(5);
    assert_eq!(p.client.world.net().error, "the game is full");
    // Saying nothing is not a way to stay either.
    let mut p = Pair::new(0, HostConfig::default(), [7; SECRET]);
    p.client.world.remove_resource::<Session>();
    p.steps(60 * 6);
    let mut closed = false;
    while let Ok(c) = p.wire.cmds[0].try_recv() {
        closed |= matches!(c, Cmd::Close(1, _));
    }
    assert!(closed || p.wire.events[1].is_closed());
}

/// Damaged and made-up data must neither crash the game nor get through.
#[test]
fn garbage_is_survived() {
    let mut x = 88172645463325252u64;
    let mut rnd = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let mut kicked = 0;
    for round in 0..300 {
        let mut p = joined(0);
        let e = p.host.world.spawn((Transform::default(), Networked { owner: 1 }, Health::default()));
        p.steps(6);
        for to in 0..2 {
            for _ in 0..20 {
                // Begins like something real, more often than not.
                let mut b: Vec<u8> = (0..rnd() % 60).map(|_| if round % 2 == 0 { rnd() as u8 } else { (rnd() % 12) as u8 }).collect();
                if let Some(k) = b.first_mut() {
                    *k = (rnd() % 14) as u8;
                }
                if b.len() > 9 && b[0] == 11 {
                    b[5..9].copy_from_slice(&40u32.to_le_bytes());
                }
                let id = 1 - to as u32;
                let _ = p.wire.events[to].try_send(if rnd() % 2 == 0 { Event::Reliable(id, b) } else { Event::Datagram(id, b) });
            }
        }
        p.host.update(1.0 / 60.0, true);
        p.client.update(1.0 / 60.0, true);
        kicked += p.host.world.net().peers.is_empty() as u32;
        if let Some(t) = p.host.world.get::<Transform>(e) {
            assert!(t.position.is_finite() && t.rotation.is_finite());
        }
        assert_eq!(p.host.world.net().status, NetStatus::Host, "the host plays on");
    }
    assert!(kicked > 250, "{kicked}");
}

fn wait(apps: &mut [&mut App], what: &str, mut done: impl FnMut(&mut [&mut App]) -> bool) {
    let start = Instant::now();
    while !done(apps) {
        assert!(start.elapsed() < Duration::from_secs(20), "waited too long until {what}");
        apps.iter_mut().for_each(|a| a.update(1.0 / 60.0, true));
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn over_real_quic() {
    let (mut h, mut c) = (app(), app());
    replace_scene(&mut h.world, "main.scene");
    h.world.host(HostConfig { port: 0, ..Default::default() });
    wait(&mut [&mut h], "the ticket is there", |a| !a[0].world.net().ticket.is_empty());
    let mut t = Ticket::parse(&h.world.net().ticket).unwrap();
    t.address = format!("127.0.0.1:{}", t.address.rsplit(':').next().unwrap());

    // A certificate other than the ticket's: someone in between.
    let mut fake = t.clone();
    fake.hash[0] ^= 1;
    c.world.join(&fake.to_string());
    wait(&mut [&mut h, &mut c], "the wrong host is refused", |a| a[1].world.net().error.contains("not the one that made this ticket"));
    let mut wrong = t.clone();
    wrong.secret[0] ^= 1;
    c.world.join(&wrong.to_string());
    wait(&mut [&mut h, &mut c], "the wrong secret is refused", |a| a[1].world.net().error.contains("no longer valid"));

    c.world.join(&t.to_string());
    wait(&mut [&mut h, &mut c], "joined", |a| a[1].world.net().status == NetStatus::Client && a[1].world.find("Door").is_some());
    let door = h.world.find("Door").unwrap();
    h.world.get_mut::<Transform>(door).unwrap().position = vec3(9.0, 8.0, 7.0);
    wait(&mut [&mut h, &mut c], "the door moved", |a| {
        let w = &a[1].world;
        w.get::<Transform>(w.find("Door").unwrap()).unwrap().position == vec3(9.0, 8.0, 7.0)
    });
    let big = vec![5; MAX_MESSAGE];
    c.world.send(To::Peer(HOST), "big", &big);
    let mut got = false;
    wait(&mut [&mut h, &mut c], "a message arrives", |a| {
        got |= a[0].world.net().received.iter().any(|m| m.from != HOST && m.data == big);
        got
    });
    c.world.leave();
    let mut left = false;
    wait(&mut [&mut h, &mut c], "the host notices", |a| {
        left |= !a[0].world.net().left.is_empty();
        left && a[0].world.net().peers.is_empty()
    });
    assert_eq!(c.world.net().status, NetStatus::Offline);
    c.world.join(&t.to_string());
    wait(&mut [&mut h, &mut c], "joined again", |a| a[1].world.net().status == NetStatus::Client);
    h.world.leave();
    wait(&mut [&mut h, &mut c], "the host is gone", |a| a[1].world.net().status == NetStatus::Offline);
    assert_eq!(c.world.net().error, "the host left");
}
