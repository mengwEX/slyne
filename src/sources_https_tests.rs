//! Actual TLS on loopback with an in-memory CA in the test client only. No host trust changes.
use super::*;
use reqwest::blocking::Client;
use rustls::{ServerConfig, ServerConnection, StreamOwned, pki_types::PrivatePkcs8KeyDer};
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

const NODES: &str =
    r#"{"proxies":[{"name":"Twin","type":"socks5","server":"127.0.0.1","port":28082}]}"#;
const KNOWN: &str = "Subscription-Userinfo: upload=100; download=200; total=1000; expire=2000000000; extra=provider-header-private-sentinel\r\n";
struct Reply {
    status: u16,
    headers: String,
    body: String,
    gate: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>,
}
impl Reply {
    fn new(status: u16, headers: &str, body: &str) -> Self {
        Self {
            status,
            headers: headers.into(),
            body: body.into(),
            gate: None,
        }
    }
}
struct Provider {
    port: u16,
    pem: String,
    replies: Arc<Mutex<VecDeque<Reply>>>,
    requests: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    join: Option<thread::JoinHandle<()>>,
}
impl Provider {
    fn new() -> Self {
        let rcgen::CertifiedKey { cert, key_pair } =
            rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
        // This unit fixture uses the same already-enabled Rustls provider as the
        // application TLS stack. It supplies no algorithm choices or TLS overrides.
        #[allow(deprecated)]
        let tls = Arc::new(
            ServerConfig::builder()
                .with_no_client_auth()
                .with_single_cert(
                    vec![cert.der().clone()],
                    PrivatePkcs8KeyDer::from(key_pair.serialize_der()).into(),
                )
                .unwrap(),
        );
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let replies = Arc::new(Mutex::new(VecDeque::<Reply>::new()));
        let queue = replies.clone();
        let requests = Arc::new(AtomicUsize::new(0));
        let counted = requests.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let join = thread::spawn(move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    break;
                }
                let socket = stream.unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                socket
                    .set_write_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let connection = ServerConnection::new(tls.clone()).unwrap();
                let mut stream = StreamOwned::new(connection, socket);
                let mut reader = BufReader::new(&mut stream);
                let mut line = String::new();
                // Rejected or untrusted handshakes produce no HTTP request.
                if !reader.read_line(&mut line).is_ok_and(|n| n > 0) {
                    continue;
                }
                assert!(line.starts_with("GET /feed?token=provider-url-private-sentinel HTTP/1."));
                loop {
                    line.clear();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                drop(reader);
                counted.fetch_add(1, Ordering::SeqCst);
                let Some(mut reply) = queue.lock().unwrap().pop_front() else {
                    panic!("unexpected extra request or redirected request")
                };
                if let Some((seen, resume)) = reply.gate.take() {
                    seen.send(()).unwrap();
                    resume.recv_timeout(Duration::from_secs(5)).unwrap();
                }
                let length = if reply
                    .headers
                    .to_ascii_lowercase()
                    .contains("content-length:")
                {
                    String::new()
                } else {
                    format!("Content-Length: {}\r\n", reply.body.len())
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {} Fixture\r\n{}{}Connection: close\r\n\r\n{}",
                    reply.status, reply.headers, length, reply.body
                );
                let _ = stream.flush();
            }
        });
        Self {
            port,
            pem: cert.pem(),
            replies,
            requests,
            stop,
            join: Some(join),
        }
    }
    fn url(&self) -> String {
        format!(
            "https://127.0.0.1:{}/feed?token=provider-url-private-sentinel",
            self.port
        )
    }
    fn trusted_test_client(&self) -> Client {
        // The public CLI deliberately has no insecure/trust override.
        config::subscription_transport(None)
            .unwrap()
            .add_root_certificate(reqwest::Certificate::from_pem(self.pem.as_bytes()).unwrap())
            .build()
            .unwrap()
    }
    fn push(&self, r: Reply) {
        self.replies.lock().unwrap().push_back(r);
    }
}
impl Drop for Provider {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(j) = self.join.take() {
            j.join().unwrap();
        }
    }
}
fn req(id: &str, source: String) -> Import {
    Import {
        source_id: id.into(),
        label: id.into(),
        source,
    }
}
fn by<'a>(v: &'a Value, id: &str) -> &'a Value {
    v["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == id)
        .unwrap()
}

#[test]
fn one_verified_tls_response_updates_only_its_source_clears_absence_and_never_stores_the_url() {
    let p = Provider::new();
    let client = p.trusted_test_client();
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("relay.toml");
    let peer = tmp.path().join("peer.json");
    fs::write(&peer, NODES).unwrap();
    let other = import(&config, req("peer", peer.to_str().unwrap().into())).unwrap();
    let other = by(&other, "peer").clone();
    p.push(Reply::new(200, KNOWN, NODES));
    let first = import_https(&config, req("dev", p.url()), &client).unwrap();
    assert_eq!(by(&first, "peer"), &other);
    let chosen = by(&first, "dev");
    let node = chosen["nodes"][0]["id"].as_str().unwrap().to_owned();
    let plan = &chosen["allowance"];
    assert_eq!(plan["remaining_bytes"], 700);
    assert_eq!(plan["expires_at_unix"], 2000000000u64);
    assert_eq!(plan["state"], "reported");
    assert!(plan["observed_at_unix"].as_u64().is_some_and(|s| s > 0));
    select(
        &config,
        Pick {
            source_id: "dev".into(),
            node_id: node.clone(),
        },
    )
    .unwrap();
    p.push(Reply::new(200, "", NODES));
    let refreshed = sync_https(
        &config,
        Import {
            source_id: "dev".into(),
            label: String::new(),
            source: p.url(),
        },
        &client,
        true,
    )
    .unwrap();
    assert_eq!(refreshed["refreshed_source_id"], "dev");
    assert_eq!(refreshed["address_stored"], false);
    assert_eq!(by(&refreshed, "dev")["label"], "dev");
    assert_eq!(by(&refreshed, "dev")["allowance"]["state"], "unknown");
    assert!(by(&refreshed, "dev")["allowance"]["remaining_bytes"].is_null());
    assert_eq!(
        refreshed["selection"],
        json!({"source_id":"dev","node_id":node,"state":"available"})
    );
    assert_eq!(by(&refreshed, "peer"), &other);
    let before = fs::read(path_of(&config).unwrap()).unwrap();
    for (r, error) in [
        (
            Reply::new(302, &format!("Location: {}\r\n", p.url()), ""),
            "provider_http_error_302",
        ),
        (
            Reply::new(200, KNOWN, "<html>private-provider-error</html>"),
            "unsupported_source_format",
        ),
        (
            Reply::new(200, "Content-Length: 2097153\r\n", ""),
            "provider_body_too_large",
        ),
    ] {
        p.push(r);
        let err = import_https(&config, req("dev", p.url()), &client).unwrap_err();
        assert_eq!(err.to_string(), error);
        assert_eq!(fs::read(path_of(&config).unwrap()).unwrap(), before);
    }
    // Exactly one request per operation. Never hit a redirect target, or follow to obtain metadata.
    assert_eq!(p.requests.load(Ordering::SeqCst), 5);
    let no_trust = import(&config, req("dev", p.url())).unwrap_err();
    assert_eq!(no_trust.to_string(), "provider_request_failed");
    assert_eq!(fs::read(path_of(&config).unwrap()).unwrap(), before);
    assert_eq!(p.requests.load(Ordering::SeqCst), 5);
    let stored = String::from_utf8(before).unwrap();
    let output = first.to_string();
    for needle in [
        "provider-url-private-sentinel",
        "provider-header-private-sentinel",
        "Subscription-Userinfo",
        "/feed?",
        "private-provider-error",
    ] {
        assert!(!stored.contains(needle) && !output.contains(needle));
    }
}

#[test]
fn slow_refresh_cannot_overwrite_a_newer_edit_and_does_not_hold_the_writer_lock() {
    let p = Provider::new();
    let tmp = tempfile::tempdir().unwrap();
    let cfg = tmp.path().join("relay.toml");
    let local = tmp.path().join("nodes.json");
    fs::write(&local, NODES).unwrap();
    import(&cfg, req("dev", local.to_str().unwrap().into())).unwrap();
    let (seen_tx, seen_rx) = mpsc::channel();
    let (resume_tx, resume_rx) = mpsc::channel();
    let mut r = Reply::new(200, KNOWN, NODES);
    r.gate = Some((seen_tx, resume_rx));
    p.push(r);
    let path = cfg.clone();
    let client = p.trusted_test_client();
    let input = req("dev", p.url());
    let pending = thread::spawn(move || import_https(&path, input, &client));
    seen_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    // Newer local refresh returns to the exact same content in the same second:
    // hashing stored bytes or timestamp alone would miss this intervening write.
    import(&cfg, req("dev", local.to_str().unwrap().into())).unwrap();
    resume_tx.send(()).unwrap();
    assert_eq!(
        pending.join().unwrap().unwrap_err().to_string(),
        "source_changed_during_refresh"
    );
    let list = list(&cfg).unwrap();
    assert_eq!(by(&list, "dev")["label"], "dev");
    assert_eq!(by(&list, "dev")["allowance"]["state"], "unknown");
}
