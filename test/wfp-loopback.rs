//! Loopback-only routing simulation. No WFP driver, installed services,
//! system proxy, routing table, process inspection, or external destination.

#[allow(dead_code)]
#[path = "../src/wfp_policy.rs"]
mod wfp_policy;

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use wfp_policy::{AppId, Capability, Policy, Route, Snapshot, Transport};

const LIMIT: Duration = Duration::from_secs(5);
const ORIGINAL_IP: [u8; 4] = [192, 0, 2, 80]; // Documentation range, never contacted.
const NORMAL: u16 = 443;
const REFUSE: u16 = 444;
const STALL: u16 = 445;

fn tune(stream: &TcpStream) -> io::Result<()> {
    stream.set_read_timeout(Some(LIMIT))?;
    stream.set_write_timeout(Some(LIMIT))
}

fn connect(addr: SocketAddr) -> io::Result<TcpStream> {
    // Only the addresses obtained by binding our own fixture listeners.
    assert!(addr.ip().is_loopback());
    let stream = TcpStream::connect_timeout(&addr, LIMIT)?;
    tune(&stream)?;
    Ok(stream)
}

struct Server {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    accepted: Arc<AtomicUsize>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    fn start(handle: impl Fn(TcpStream) -> io::Result<()> + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let accepted = Arc::new(AtomicUsize::new(0));
        let running = Arc::clone(&stop);
        let counter = Arc::clone(&accepted);
        let handle = Arc::new(handle);
        let thread = thread::spawn(move || {
            let mut children = Vec::new();
            while !running.load(SeqCst) {
                match listener.accept() {
                    Ok((stream, from)) => {
                        assert!(from.ip().is_loopback());
                        counter.fetch_add(1, SeqCst);
                        let handle = Arc::clone(&handle);
                        children.push(thread::spawn(move || {
                            stream.set_nonblocking(false).unwrap();
                            tune(&stream).unwrap();
                            handle(stream).unwrap();
                        }));
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(e) => panic!("fixture accept error: {e}"),
                }
            }
            for child in children {
                child.join().unwrap();
            }
        });
        Self { addr, stop, accepted, thread: Some(thread) }
    }

    fn count(&self) -> usize {
        self.accepted.load(SeqCst)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, SeqCst);
        if let Some(t) = self.thread.take() {
            let outcome = t.join();
            if !thread::panicking() {
                outcome.unwrap();
            }
        }
    }
}

fn read<const N: usize>(stream: &mut TcpStream) -> io::Result<[u8; N]> {
    let mut value = [0; N];
    stream.read_exact(&mut value)?;
    Ok(value)
}

fn echo(mut stream: TcpStream, marker: u8) -> io::Result<()> {
    let mut request = [0_u8];
    loop {
        match stream.read(&mut request)? {
            0 => return Ok(()),
            _ => stream.write_all(&[marker, request[0]])?,
        }
    }
}

fn mock_socks(stream: TcpStream) -> io::Result<()> {
    mock_socks_with(stream, |_| Ok(()))
}

fn mock_socks_with(
    mut stream: TcpStream,
    before_reply: impl FnOnce(u16) -> io::Result<()>,
) -> io::Result<()> {
    assert_eq!(read::<3>(&mut stream)?, [5, 1, 0]);
    stream.write_all(&[5, 0])?;
    let request = read::<10>(&mut stream)?;
    assert_eq!(&request[..4], &[5, 1, 0, 1]);
    assert_eq!(&request[4..8], &ORIGINAL_IP);
    let port = u16::from_be_bytes([request[8], request[9]]);
    assert!(port == NORMAL || port == REFUSE || port == STALL);
    before_reply(port)?;
    let code = if port == REFUSE { 5 } else { 0 };
    stream.write_all(&[5, code, 0, 1, 127, 0, 0, 1, 0, 0])?;
    if code == 0 { echo(stream, b'P') } else { Ok(()) }
}

fn broker(mut client: TcpStream, upstream: SocketAddr) -> io::Result<()> {
    // Test-only metadata injected by the harness. The production equivalent
    // must come from authenticated OS redirect context; this is not WFP.
    let synthetic_port = read::<2>(&mut client)?;
    let mut remote = connect(upstream)?;
    remote.write_all(&[5, 1, 0])?;
    if read::<2>(&mut remote)? != [5, 0] {
        return client.write_all(b"E");
    }
    let mut request = [5, 1, 0, 1, 0, 0, 0, 0, 0, 0];
    request[4..8].copy_from_slice(&ORIGINAL_IP);
    request[8..].copy_from_slice(&synthetic_port);
    remote.write_all(&request)?;
    let reply = read::<10>(&mut remote)?;
    if reply[..4] != [5, 0, 0, 1] {
        return client.write_all(b"E");
    }
    client.write_all(b"K")?;
    let mut client_reader = client.try_clone()?;
    let mut remote_writer = remote.try_clone()?;
    thread::scope(|scope| {
        let upload = scope.spawn(move || {
            let result = io::copy(&mut client_reader, &mut remote_writer);
            let _ = remote_writer.shutdown(Shutdown::Write);
            result
        });
        let download = io::copy(&mut remote, &mut client);
        let _ = client.shutdown(Shutdown::Write);
        let uploaded = upload.join().unwrap();
        uploaded.and(download).map(|_| ())
    })
}

fn app(path: &str) -> AppId {
    let bytes = path.encode_utf16().flat_map(u16::to_le_bytes).collect();
    AppId::from_wfp_bytes(bytes).unwrap()
}

#[derive(Clone, Copy)]
enum Dial {
    Direct(SocketAddr),
    Broker { endpoint: SocketAddr, original_port: u16 },
}

impl Dial {
    fn connect(self) -> io::Result<TcpStream> {
        match self {
            Self::Direct(endpoint) => connect(endpoint),
            Self::Broker { endpoint, original_port } => {
                let mut socket = connect(endpoint)?;
                socket.write_all(&original_port.to_be_bytes())?;
                if read::<1>(&mut socket)? != *b"K" {
                    return Err(io::Error::new(io::ErrorKind::ConnectionRefused, "mock upstream refused"));
                }
                Ok(socket)
            }
        }
    }
}

struct Harness {
    direct: Server,
    proxy: Server,
    upstream: Server,
    policy: Policy,
    revision: u64,
    ack: Snapshot,
}

impl Harness {
    fn new() -> Self {
        Self::with_upstream(mock_socks)
    }

    fn with_upstream(handle: impl Fn(TcpStream) -> io::Result<()> + Send + Sync + 'static) -> Self {
        let upstream = Server::start(handle);
        let endpoint = upstream.addr;
        let mut ack = Snapshot::default();
        ack.backend_changed(Some(1));
        Self {
            direct: Server::start(|stream| echo(stream, b'D')),
            proxy: Server::start(move |stream| broker(stream, endpoint)),
            upstream,
            policy: Policy::default(),
            revision: 0,
            ack,
        }
    }

    fn replace(&mut self, rev: u64, selected: &[AppId], excluded: &[AppId]) -> bool {
        if rev <= self.revision { return false; }
        let candidate = Policy::compile(selected.iter().cloned(), excluded.iter().cloned());
        assert!(self.ack.acknowledge(1, rev, rev));
        self.policy = candidate;
        self.revision = rev;
        true
    }

    fn route(&self, owner: Option<&AppId>, transport: Transport, port: u16) -> Route {
        self.policy.classify(
            Capability::WfpTcpV4, transport, owner, (Ipv4Addr::from(ORIGINAL_IP), port).into(),
        )
    }

    fn plan(&self, owner: Option<&AppId>, port: u16) -> Dial {
        match self.route(owner, Transport::Tcp, port) {
            Route::Direct => Dial::Direct(self.direct.addr),
            Route::RedirectToOwnedBroker => Dial::Broker { endpoint: self.proxy.addr, original_port: port },
        }
    }

    fn new_tcp(&self, owner: Option<&AppId>, port: u16) -> io::Result<TcpStream> {
        self.plan(owner, port).connect()
    }
}

fn verify(stream: &mut TcpStream, marker: u8, payload: u8) {
    stream.write_all(&[payload]).unwrap();
    assert_eq!(read::<2>(stream).unwrap(), [marker, payload]);
}

#[test]
fn new_tcp_uses_exact_selection_and_old_sockets_keep_their_route() {
    let mut h = Harness::new();
    let first = app(r"C:\Apps\Dev\worker.exe");
    let other = app(r"C:\Apps\Game\worker.exe");
    let game = app(r"C:\Games\sample.exe");
    let mut before = h.new_tcp(Some(&first), NORMAL).unwrap();
    verify(&mut before, b'D', b'0');
    assert!(h.replace(1, &[first.clone(), game.clone()], std::slice::from_ref(&game)));
    assert!(h.ack.is_live(1));
    verify(&mut before, b'D', b'1');

    // Same basename, excluded app and unattributed sockets never enter broker.
    for owner in [None, Some(&other), Some(&game)] {
        verify(&mut h.new_tcp(owner, NORMAL).unwrap(), b'D', b'2');
    }
    assert_eq!(h.proxy.count(), 0);
    assert_eq!(h.upstream.count(), 0);

    let mut selected = h.new_tcp(Some(&first), NORMAL).unwrap();
    verify(&mut selected, b'P', b'3');
    assert!(!h.replace(1, &[], &[])); // stale revisions cannot override
    assert!(h.ack.is_live(1));
    assert!(h.replace(2, &[], &[]));
    assert!(h.ack.is_live(2));

    verify(&mut selected, b'P', b'4'); // old proxied connection unchanged
    verify(&mut h.new_tcp(Some(&first), NORMAL).unwrap(), b'D', b'5');
    assert_eq!(h.proxy.count(), 1);
    assert_eq!(h.upstream.count(), 1);
}

#[test]
fn proxy_refusal_cannot_fall_back_and_selected_udp_bypasses() {
    let mut h = Harness::new();
    let selected = app(r"C:\Apps\sample.exe");
    assert!(h.replace(1, std::slice::from_ref(&selected), &[]));
    assert_eq!(h.new_tcp(Some(&selected), REFUSE).unwrap_err().kind(), io::ErrorKind::ConnectionRefused);
    assert_eq!((h.direct.count(), h.proxy.count(), h.upstream.count()), (0, 1, 1));

    // UDP stays on the independent direct fixture, not the TCP transport.
    assert_eq!(h.route(Some(&selected), Transport::Udp, NORMAL), Route::Direct);
    let dns = h.route(Some(&selected), Transport::Tcp, 53);
    assert_eq!(dns, Route::Direct);
    let client = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let sink = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    sink.set_read_timeout(Some(LIMIT)).unwrap();
    client.send_to(b"independent", sink.local_addr().unwrap()).unwrap();
    let mut data = [0u8; 11];
    let (len, _) = sink.recv_from(&mut data).unwrap();
    assert_eq!(&data[..len], b"independent");
    assert_eq!((h.proxy.count(), h.upstream.count()), (1, 1));
}


#[test]
fn stalled_selected_socks_handshake_does_not_hold_direct_flows() {
    use std::sync::Mutex;
    use std::sync::mpsc::{TryRecvError, sync_channel};
    use std::time::Instant;

    const TCP_CHECKS: usize = 24;
    const UDP_CHECKS: usize = 16;
    let (entered_tx, entered_rx) = sync_channel(1);
    let (release_tx, release_rx) = sync_channel(1);
    let release_rx = Mutex::new(release_rx);
    let mut h = Harness::with_upstream(move |stream| {
        mock_socks_with(stream, |port| {
            if port == STALL {
                entered_tx.send(()).unwrap();
                release_rx.lock().unwrap().recv_timeout(LIMIT).unwrap();
            }
            Ok(())
        })
    });
    let selected = app(r"C:\Apps\Dev\worker.exe");
    let game_like = app(r"C:\Apps\Game\worker.exe");
    assert!(h.replace(1, std::slice::from_ref(&selected), &[]));

    let plan = h.plan(Some(&selected), STALL);
    assert!(matches!(plan, Dial::Broker { .. }));
    let (pending_tx, pending_rx) = sync_channel(1);
    let pending = thread::spawn(move || pending_tx.send(plan.connect()).unwrap());
    entered_rx.recv_timeout(LIMIT).unwrap();
    let blocked_since = Instant::now();
    assert_eq!(h.upstream.count(), 1);
    assert!(matches!(pending_rx.try_recv(), Err(TryRecvError::Empty)));

    let direct = h.plan(Some(&game_like), NORMAL);
    assert!(matches!(direct, Dial::Direct(_)));
    assert_eq!(h.route(Some(&game_like), Transport::Udp, NORMAL), Route::Direct);

    // Complete all independent direct traffic *before* allowing the blocked
    // upstream to respond. This is ordering evidence, not a latency target.
    thread::scope(|scope| {
        let jobs: Vec<_> = (0..TCP_CHECKS)
            .map(|n| scope.spawn(move || {
                let mut conn = direct.connect().unwrap();
                verify(&mut conn, b'D', n as u8);
            }))
            .collect();
        let udp = scope.spawn(|| {
            let client = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let sink = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            sink.set_read_timeout(Some(LIMIT)).unwrap();
            for n in 0..UDP_CHECKS {
                client.send_to(&[n as u8], sink.local_addr().unwrap()).unwrap();
                let mut value = [0];
                assert_eq!(sink.recv_from(&mut value).unwrap().0, 1);
                assert_eq!(value, [n as u8]);
            }
        });
        for job in jobs {
            job.join().unwrap();
        }
        udp.join().unwrap();
    });
    assert_eq!(h.direct.count(), TCP_CHECKS);
    assert_eq!((h.proxy.count(), h.upstream.count()), (1, 1));
    let controls_elapsed = blocked_since.elapsed();

    // A different selected connection must also be independent of the stall.
    let mut normal = h.new_tcp(Some(&selected), NORMAL).unwrap();
    verify(&mut normal, b'P', b'1');
    assert_eq!((h.proxy.count(), h.upstream.count()), (2, 2));
    assert!(h.replace(2, &[], &[]));
    verify(&mut h.new_tcp(Some(&selected), NORMAL).unwrap(), b'D', b'2');
    assert!(matches!(pending_rx.try_recv(), Err(TryRecvError::Empty)));

    // Releasing the original pre-toggle connection preserves its chosen route.
    release_tx.send(()).unwrap();
    let mut recovered = pending_rx.recv_timeout(LIMIT).unwrap().unwrap();
    pending.join().unwrap();
    verify(&mut recovered, b'P', b'3');
    assert_eq!((h.proxy.count(), h.upstream.count()), (2, 2));
    assert_eq!(h.direct.count(), TCP_CHECKS + 1);
    println!(
        "loopback only: {TCP_CHECKS} parallel TCP controls + {UDP_CHECKS} UDP controls in \
         {controls_elapsed:?} before a knowingly stalled SOCKS handshake was released"
    );
}
