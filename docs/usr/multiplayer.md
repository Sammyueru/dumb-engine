# Multiplayer

Let players join each other's games, over an encrypted connection.

One player hosts. The host decides what is true, and everyone else sees the result. A dedicated server is simply a host where nobody plays.

## Host and join

```rust
use dumb_engine::*;

fn menu(w: &mut World) {
    if w.input().key_pressed(Key::KeyH) {
        w.host(HostConfig::default());
    }
    if w.net().status == NetStatus::Host && w.input().key_pressed(Key::KeyT) {
        let ticket = w.net().ticket.clone();
        w.log(Level::Info, ticket);
    }
}

fn enter(w: &mut World, ticket: &str) {
    w.join(ticket);
}
```

Hosting gives you a ticket, a short text such as `dumb://192.168.1.20:7777/#...`. Whoever has it can join. Send it in a chat, or show it in the game.

> Important: The address in the ticket is that of the host's own network. To play over the internet, the host has to forward UDP port 7777 in their router, and players replace the address in the ticket with the public one. The engine does not connect players through routers by itself, and there is no matchmaking service.

## Sharing entities

Add `Networked` to an entity and all its components are kept the same for everyone. Create it on the host, and it appears for all players; despawn it, and it is gone everywhere. Players that join later get everything at once. Things that never change, such as walls, do not need it if they are in the scene, because the others load that scene too. When the host changes the scene, everyone follows.

Children are included if they have `Networked` themselves, or come from a placed scene.

## Who controls what

The host simulates everything, unless you give an entity to a player. That makes their own character respond immediately:

```rust
use dumb_engine::*;

fn welcome(w: &mut World) {
    if w.net().status != NetStatus::Host {
        return;
    }
    for player in w.net().joined.clone() {
        let ball = w.instantiate("scenes/ball.scene", Transform::at(0.0, 1.0, 0.0));
        w.set_owner(ball, player); // makes it networked as well
    }
}

fn steer(w: &mut World, ball: Entity) {
    if w.is_mine(ball) {
        let d = w.input().movement();
        w.push(ball, Push::Force(vec3(d.x, 0.0, -d.y) * 500.0));
    }
}
```

Owners only decide on `Transform`, `Velocity` and `Velocity2D`. Everything else, such as health and scores, stays with the host. `w.net_mut().owner_writes` changes that list; set it to the same on all machines. When a player leaves, what they own is removed.

`w.is_host()` tells whether this machine decides, and is also true when nobody is connected. Use it around code that hands out points or spawns enemies, and the same game works alone and together.

## Messages

For things that happen rather than things that are, send a message. It arrives for certain, and in order.

```rust
use dumb_engine::*;

fn chat(w: &mut World) {
    w.send(To::All, "chat", "hello".as_bytes());
    for m in w.net().received.clone() {
        if m.name == "chat" {
            let text = String::from_utf8_lossy(&m.data).into_owned();
            w.log(Level::Info, format!("{}: {text}", m.from));
        }
    }
}
```

Circuits have `net.send` and `event.message`. A message is at most 60 KiB.

## Security

The connection uses QUIC with TLS 1.3, so nobody on the way can read or change anything. The ticket contains a fingerprint of the host's certificate, so nobody can pretend to be the host, and a secret, so nobody can join without having been given one.

- Treat a ticket like a key to the game. Host again to get a new one.
- With `open: true`, no secret is needed. Anyone who has the address and fingerprint can join.
- Set `identity` to a file to keep the same ticket after a restart. That file holds a private key; do not share it.

What the engine cannot do is judge what other players send. Their game may have been changed.

- `from` in a message is certain, but `data` can be anything. Check it.
- Owners decide where their entities are. In a competitive game, let the host check whether a move is possible, or keep all entities with the host and send only the input.

The engine limits how much each player can send, and drops those who send nonsense. That protects the game, not your internet connection.

## Trying it

Run two copies on one computer. `examples/playground` in the engine's repository does this with the ticket in an environment variable. `w.net()` also has the `ping`, and how many bytes went back and forth.
