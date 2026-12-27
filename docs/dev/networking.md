# Networking

The protocol, and what it assumes about the other side.

The part that games see is [net.rs](../../crates/engine/src/net.rs) in `dumb_engine`; it has no dependencies. `dumb_net` does the work.

| File | What it does |
| --- | --- |
| [transport.rs](../../crates/net/src/transport.rs) | QUIC connections, on a thread of their own |
| [session.rs](../../crates/net/src/session.rs) | Players, entities, messages |
| [wire.rs](../../crates/net/src/wire.rs) | Bytes to values and back |

## State

The host gives each networked entity a number, and sends it in full once, over the reliable stream. After that, only components that changed are sent, in datagrams of at most 1100 bytes.

Datagrams can get lost. Each side confirms which ones arrived, and for each component the sender knows what the other has. A value is sent again until it, or a newer one, was confirmed. There is no waiting for old data, and no full state from time to time.

When there is more to send than `bandwidth` allows, what has waited the longest goes first.

Owners do the same towards the host, for the components in `owner_writes`. The host checks that the sender is the owner, applies the values, and sends them to the others.

Transforms from elsewhere are shown two ticks late, so that there are always two to move between.

## Entities on both sides

Things that are in the scene exist on both sides already. They are matched by their id in the scene, or their path inside a placed scene, instead of being created twice.

Component types are matched by name when a player joins, and their fields as well. A component that the other side does not have, or has with other fields, is left out.

## Security

Everything that arrives is treated as if an attacker made it.

- TLS 1.3 comes from rustls and ring. The host's certificate is its own, and the ticket has its SHA-256, which is the only thing the client accepts.
- Secrets are compared in constant time.
- Until a client has introduced itself, it can only do that, and has 5 seconds.
- Addresses are confirmed with QUIC's Retry before any work is done for them.
- Reading never panics, and never reserves more memory than there is data. NaN and infinity are refused.
- Per client: 512 KiB and 120 messages per second, 4096 different texts, 256 KiB per message on the wire, 16 MiB waiting to be sent. Who goes beyond is slowed down or disconnected.

Key exchange is not post-quantum, because ring does not offer that.

Not covered: connecting through routers, moving to another host when the host leaves, and undoing or predicting for lag compensation.

## Changing the protocol

Raise `PROTOCOL` in `session.rs`. Versions that differ refuse each other with a clear message.
