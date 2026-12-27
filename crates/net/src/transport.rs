//! QUIC connections, on a thread of their own. TLS 1.3 encrypts and authenticates everything.
//!
//! Hosts make their own certificate. Its SHA-256 hash is part of the ticket, and that is the only
//! certificate a joining machine accepts, so nobody in between can pose as the host, and no certificate
//! authority or domain is needed.

use dumb_engine::HostConfig;
use quinn::{Connection, Endpoint, VarInt, crypto::rustls::*};
use rustls::{
    DigitallySignedStruct, SignatureScheme,
    client::danger::*,
    crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature},
    pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, UnixTime},
};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv6Addr, SocketAddr, UdpSocket},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc::*;

pub enum Cmd {
    Reliable(u32, Vec<u8>),
    /// At most [`MAX_DATAGRAM`] bytes, which may get lost.
    Datagram(u32, Vec<u8>),
    Close(u32, String),
}
#[derive(Debug, PartialEq)]
pub enum Event {
    /// Hosting has begun, with this ticket.
    Ready(String),
    Opened(u32),
    Reliable(u32, Vec<u8>),
    Datagram(u32, Vec<u8>),
    Closed(u32, String),
    /// Nothing more will come.
    Failed(String),
}
/// The game's end of the thread. Dropping it closes all connections.
pub struct Transport {
    pub cmd: UnboundedSender<Cmd>,
    pub event: Receiver<Event>,
}

/// What fits into a UDP packet on nearly any network, with QUIC's own data.
pub const MAX_DATAGRAM: usize = 1100;
/// The largest reliable message.
pub const MAX_FRAME: usize = 256 * 1024;
const ALPN: &[u8] = b"dumb/1";
/// What a client may send per second; also the largest burst.
const CLIENT_RATE: f32 = 512.0 * 1024.0;
/// Data waiting for a machine that does not take it. Beyond this, it is disconnected.
const MAX_QUEUED: usize = 16 * 1024 * 1024;
/// Connections beyond the players, for those that are still introducing themselves.
const EXTRA: usize = 16;

pub const SECRET: usize = 16;

/// `dumb://address:port/#hash.secret`. What follows the `#` is what must not be public.
#[derive(Clone, Debug, PartialEq)]
pub struct Ticket {
    pub address: String,
    pub hash: [u8; 32],
    pub secret: [u8; SECRET],
}
impl Ticket {
    pub fn parse(s: &str) -> Result<Ticket, String> {
        let err = || "this is not a valid ticket".to_string();
        let (address, rest) = s.trim().strip_prefix("dumb://").and_then(|s| s.split_once("/#")).ok_or_else(err)?;
        let (hash, secret) = rest.split_once('.').ok_or_else(err)?;
        let hash = unhex(hash).ok_or_else(err)?;
        let secret = if secret == "open" { [0; SECRET] } else { unhex(secret).ok_or_else(err)? };
        Ok(Ticket { address: address.into(), hash, secret })
    }
}
impl std::fmt::Display for Ticket {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "dumb://{}/#{}.{}", self.address, hex(&self.hash), if self.secret == [0; SECRET] { "open".into() } else { hex(&self.secret) })
    }
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}
fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    let mut out = [0; N];
    if s.len() != N * 2 || !s.is_ascii() {
        return None;
    }
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b).expect("the system has no random numbers");
    b
}
fn sha256(b: &[u8]) -> [u8; 32] {
    ring::digest::digest(&ring::digest::SHA256, b).as_ref().try_into().unwrap()
}

// ---- certificates ------------------------------------------------------------------------------

/// Certificate, key, and the secret of tickets.
type Identity = (Vec<u8>, Vec<u8>, [u8; SECRET]);

fn new_identity() -> Result<Identity, String> {
    let c = rcgen::generate_simple_self_signed(["dumb".to_string()]).map_err(|e| e.to_string())?;
    Ok((c.cert.der().to_vec(), c.signing_key.serialize_der(), random()))
}

fn identity(file: Option<&Path>) -> Result<Identity, String> {
    let Some(file) = file else { return new_identity() };
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", file.display());
    if let Ok(s) = std::fs::read_to_string(file) {
        let parts: Vec<Vec<u8>> = s
            .lines()
            .filter(|l| !l.starts_with('#'))
            .map(|l| l.as_bytes().chunks(2).filter_map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect())
            .collect();
        let [cert, key, secret] = <[Vec<u8>; 3]>::try_from(parts).map_err(|_| err(&"damaged; delete it to get a new one"))?;
        return Ok((cert, key, secret.try_into().map_err(|_| err(&"damaged; delete it to get a new one"))?));
    }
    let i = new_identity()?;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let text = format!("# Private key of a Dumb Engine game server. Do not share this file.\n{}\n{}\n{}\n", hex(&i.0), hex(&i.1), hex(&i.2));
    o.open(file).and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes())).map_err(|e| err(&e))?;
    Ok(i)
}

/// Accepts exactly one certificate. The handshake signature is still checked, which proves that the
/// other side has the private key as well.
#[derive(Debug)]
struct Pinned([u8; 32], Arc<CryptoProvider>);
impl ServerCertVerifier for Pinned {
    fn verify_server_cert(&self, cert: &CertificateDer, _: &[CertificateDer], _: &ServerName, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        if sha256(cert) == self.0 {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(rustls::CertificateError::ApplicationVerificationFailure))
        }
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(m, c, d, &self.1.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(m, c, d, &self.1.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.1.signature_verification_algorithms.supported_schemes()
    }
}

/// *ring* has no key exchange that withstands quantum computers, which is why rustls advises against it.
/// The alternative takes a megabyte more and is hard to cross-compile, and nobody gains from decrypting
/// a recorded game in twenty years.
#[allow(deprecated)]
fn provider() -> CryptoProvider {
    rustls::crypto::ring::default_provider()
}

fn limits() -> Arc<quinn::TransportConfig> {
    let mut t = quinn::TransportConfig::default();
    t.max_concurrent_bidi_streams(1u8.into())
        .max_concurrent_uni_streams(0u8.into())
        .stream_receive_window(VarInt::from_u32(1 << 20))
        .receive_window(VarInt::from_u32(1 << 20))
        .datagram_receive_buffer_size(Some(1 << 18))
        .datagram_send_buffer_size(1 << 18)
        .keep_alive_interval(Some(Duration::from_secs(2)))
        .max_idle_timeout(Some(VarInt::from_u32(10_000).into()));
    Arc::new(t)
}

// ---- starting ----------------------------------------------------------------------------------

/// This machine's address in the local network, as far as it can tell. Sends nothing.
fn local_ip() -> IpAddr {
    let find = |bind: &str, to: &str| -> Option<IpAddr> {
        let s = UdpSocket::bind(bind).ok()?;
        s.connect(to).ok()?;
        Some(s.local_addr().ok()?.ip())
    };
    find("0.0.0.0:0", "192.0.2.1:9").or_else(|| find("[::]:0", "[2001:db8::1]:9")).unwrap_or(IpAddr::from([127, 0, 0, 1]))
}

fn bind(port: u16) -> std::io::Result<UdpSocket> {
    use socket2::*;
    // One socket for IPv6 and IPv4, where there is IPv6.
    let both = || -> std::io::Result<UdpSocket> {
        let s = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP))?;
        s.set_only_v6(false)?;
        s.bind(&SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)).into())?;
        Ok(s.into())
    };
    both().or_else(|e| if e.kind() == std::io::ErrorKind::AddrInUse { Err(e) } else { UdpSocket::bind(("0.0.0.0", port)) })
}

/// Starts hosting. Also returns the secret that others must show.
pub fn host(c: &HostConfig) -> Result<(Transport, [u8; SECRET]), String> {
    let (cert, key, mut secret) = identity(c.identity.as_deref())?;
    if c.open {
        secret = [0; SECRET];
    }
    let hash = sha256(&cert);
    let mut tls = rustls::ServerConfig::builder_with_provider(provider().into())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .and_then(|b| b.with_no_client_auth().with_single_cert(vec![cert.into()], PrivatePkcs8KeyDer::from(key).into()))
        .map_err(|e| e.to_string())?;
    tls.alpn_protocols = vec![ALPN.into()];
    let mut cfg = quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(tls).map_err(|e| e.to_string())?));
    cfg.transport_config(limits()).max_incoming(64);
    let socket = bind(c.port).map_err(|e| format!("cannot open UDP port {}: {e}", c.port))?;
    let port = socket.local_addr().map_err(|e| e.to_string())?.port();
    let max = c.max_players as usize + EXTRA;
    let t = start(move |events, conns| async move {
        let ep = Endpoint::new(Default::default(), Some(cfg), socket, Arc::new(quinn::TokioRuntime)).map_err(|e| e.to_string())?;
        let ticket = Ticket { address: SocketAddr::new(local_ip(), port).to_string(), hash, secret };
        let _ = events.send(Event::Ready(ticket.to_string())).await;
        let accept = ep.clone();
        tokio::spawn(async move {
            let mut id = 0;
            while let Some(inc) = accept.accept().await {
                // Whoever fakes a sender address never gets the answer, and so costs us next to nothing.
                if !inc.remote_address_validated() && inc.may_retry() {
                    let _ = inc.retry();
                } else if accept.open_connections() >= max {
                    inc.refuse();
                } else {
                    id += 1;
                    let (events, conns) = (events.clone(), conns.clone());
                    tokio::spawn(async move {
                        if let Ok(Ok(c)) = tokio::time::timeout(Duration::from_secs(5), inc).await {
                            serve(id, c, true, events, conns).await
                        }
                    });
                }
            }
        });
        Ok(ep)
    })?;
    Ok((t, secret))
}

/// Connects to a host. Its connection has the number 0.
pub fn join(ticket: &Ticket) -> Result<Transport, String> {
    let ring: Arc<CryptoProvider> = provider().into();
    let mut tls = rustls::ClientConfig::builder_with_provider(ring.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| e.to_string())?
        .dangerous() // rustls calls every verifier but its own that; see `Pinned`
        .with_custom_certificate_verifier(Arc::new(Pinned(ticket.hash, ring)))
        .with_no_client_auth();
    tls.alpn_protocols = vec![ALPN.into()];
    let mut cfg = quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(tls).map_err(|e| e.to_string())?));
    cfg.transport_config(limits());
    let address = ticket.address.clone();
    start(move |events, conns| async move {
        let found: Vec<SocketAddr> = tokio::net::lookup_host(&address).await.map_err(|e| format!("cannot find {address}: {e}"))?.collect();
        let mut why = format!("cannot find {address}");
        for a in found {
            let any: SocketAddr = if a.is_ipv4() { ([0, 0, 0, 0], 0).into() } else { (Ipv6Addr::UNSPECIFIED, 0).into() };
            let mut ep = Endpoint::client(any).map_err(|e| e.to_string())?;
            ep.set_default_client_config(cfg.clone());
            let r = match ep.connect(a, "dumb") {
                Ok(c) => tokio::time::timeout(Duration::from_secs(8), c).await.map_err(|_| "no answer".to_string()).and_then(|r| r.map_err(|e| explain(&e))),
                Err(e) => Err(e.to_string()),
            };
            match r {
                Ok(c) => {
                    let e = events.clone();
                    tokio::spawn(async move {
                        serve(0, c, false, events, conns).await;
                        let _ = e.send(Event::Failed(String::new())).await;
                    });
                    return Ok(ep);
                }
                Err(e) => why = format!("cannot connect to {a}: {e}"),
            }
        }
        Err(why)
    })
}

fn explain(e: &quinn::ConnectionError) -> String {
    match e {
        quinn::ConnectionError::ApplicationClosed(a) => String::from_utf8_lossy(&a.reason).into_owned(),
        quinn::ConnectionError::TimedOut => "the connection was lost".into(),
        quinn::ConnectionError::LocallyClosed => "closed".into(),
        quinn::ConnectionError::TransportError(t) if t.to_string().contains("certificate") => "the host is not the one that made this ticket".into(),
        e => e.to_string(),
    }
}

// ---- the thread --------------------------------------------------------------------------------

struct Conn {
    c: Connection,
    out: UnboundedSender<Vec<u8>>,
    queued: Arc<AtomicUsize>,
}
type Conns = Arc<std::sync::Mutex<HashMap<u32, Conn>>>;

fn start<F, R>(begin: F) -> Result<Transport, String>
where
    F: FnOnce(Sender<Event>, Conns) -> R + Send + 'static,
    R: Future<Output = Result<Endpoint, String>> + Send + 'static,
{
    let (cmd, mut cmds) = unbounded_channel::<Cmd>();
    // Bounded, so that nobody can fill our memory while the game is busy.
    let (events, event) = channel(4096);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let run = async move {
        let conns = Conns::default();
        let ep = tokio::select! {
            r = begin(events.clone(), conns.clone()) => match r {
                Ok(ep) => ep,
                Err(e) => {
                    let _ = events.send(Event::Failed(e)).await;
                    return;
                }
            },
            _ = async { while cmds.recv().await.is_some() {} } => return,
        };
        while let Some(c) = cmds.recv().await {
            let conns = conns.lock().unwrap();
            match c {
                Cmd::Reliable(id, b) => {
                    if let Some(k) = conns.get(&id) {
                        if k.queued.fetch_add(b.len(), Relaxed) > MAX_QUEUED {
                            k.c.close(1u8.into(), b"too slow");
                        }
                        let _ = k.out.send(b);
                    }
                }
                Cmd::Datagram(id, b) => {
                    if let Some(k) = conns.get(&id) {
                        let _ = k.c.send_datagram(b.into());
                    }
                }
                Cmd::Close(id, why) => {
                    if let Some(k) = conns.get(&id) {
                        k.c.close(1u8.into(), why.as_bytes());
                    }
                }
            }
        }
        ep.close(0u8.into(), b"the host left");
        let _ = tokio::time::timeout(Duration::from_millis(500), ep.wait_idle()).await;
    };
    std::thread::Builder::new().name("network".into()).spawn(move || rt.block_on(run)).map_err(|e| e.to_string())?;
    Ok(Transport { cmd, event })
}

/// Everything about one connection, until it ends.
async fn serve(id: u32, c: Connection, server: bool, events: Sender<Event>, conns: Conns) {
    let hello = Duration::from_secs(5);
    let streams = if server { tokio::time::timeout(hello, c.accept_bi()).await.ok().and_then(Result::ok) } else { c.open_bi().await.ok() };
    let Some((mut tx, mut rx)) = streams else { return c.close(1u8.into(), b"no introduction") };
    let (out, mut outgoing) = unbounded_channel::<Vec<u8>>();
    let queued = Arc::new(AtomicUsize::new(0));
    conns.lock().unwrap().insert(id, Conn { c: c.clone(), out, queued: queued.clone() });
    if events.send(Event::Opened(id)).await.is_err() {
        return;
    }

    let write = async {
        while let Some(b) = outgoing.recv().await {
            queued.fetch_sub(b.len(), Relaxed);
            if tx.write_all(&(b.len() as u32).to_le_bytes()).await.is_err() || tx.write_all(&b).await.is_err() {
                return;
            }
        }
    };
    let budget = std::sync::Mutex::new((CLIENT_RATE, Instant::now()));
    // Takes from the budget and returns how much it is overdrawn, in seconds.
    let spend = |n: usize| {
        let b = &mut *budget.lock().unwrap();
        let now = Instant::now();
        b.0 = (b.0 + (now - b.1).as_secs_f32() * CLIENT_RATE).min(CLIENT_RATE) - n as f32;
        b.1 = now;
        if server { (-b.0 / CLIENT_RATE).max(0.0) } else { 0.0 }
    };
    let read = async {
        loop {
            let mut len = [0; 4];
            if rx.read_exact(&mut len).await.is_err() {
                return;
            }
            let len = u32::from_le_bytes(len) as usize;
            if len > MAX_FRAME {
                return c.close(1u8.into(), b"message too large");
            }
            // Grows as data arrives, not by what the other side promises.
            let mut b = vec![];
            while b.len() < len {
                match rx.read_chunk(len - b.len(), true).await {
                    Ok(Some(k)) => b.extend_from_slice(&k.bytes),
                    _ => return,
                }
            }
            // Not reading for a while makes QUIC slow the sender down.
            let wait = spend(len + 4);
            if events.send(Event::Reliable(id, b)).await.is_err() {
                return;
            }
            if wait > 0.0 {
                tokio::time::sleep(Duration::from_secs_f32(wait)).await;
            }
        }
    };
    let datagrams = async {
        while let Ok(b) = c.read_datagram().await {
            if spend(b.len()) == 0.0 {
                let _ = events.try_send(Event::Datagram(id, b.into()));
            }
        }
    };
    tokio::select! { _ = write => {}, _ = read => {}, _ = datagrams => {}, _ = c.closed() => {} }
    // Closing replaces the reason that the other side gave, so ask for that first.
    let why = c.close_reason().map_or("the connection was lost".into(), |e| explain(&e));
    c.close(1u8.into(), b"closed");
    conns.lock().unwrap().remove(&id);
    let _ = events.send(Event::Closed(id, why)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tickets() {
        let t = Ticket { address: "[::1]:7777".into(), hash: random(), secret: random() };
        assert_eq!(Ticket::parse(&format!(" {t}\n")), Ok(t.clone()));
        let open = Ticket { secret: [0; SECRET], ..t };
        assert!(open.to_string().ends_with(".open"));
        assert_eq!(Ticket::parse(&open.to_string()), Ok(open));
        for bad in ["", "dumb://", "dumb://a:1/#", "dumb://a:1/#00.00", "http://a/#b.c", "dumb://a/#\u{e9}.\u{e9}"] {
            assert!(Ticket::parse(bad).is_err());
        }
    }

    #[test]
    fn identity_is_kept() {
        let f = std::env::temp_dir().join(format!("dumb-identity-{}", std::process::id()));
        let a = identity(Some(&f)).unwrap();
        assert_eq!(identity(Some(&f)).unwrap(), a);
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&f).unwrap().permissions()) & 0o777, 0o600);
        std::fs::write(&f, "x").unwrap();
        assert!(identity(Some(&f)).unwrap_err().contains("damaged"));
        std::fs::remove_file(f).unwrap();
    }
}
