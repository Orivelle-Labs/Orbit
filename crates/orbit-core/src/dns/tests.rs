use super::*;
use std::{
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Child, Command, Stdio},
};

struct Peer {
    child: Child,
    root: tempfile::TempDir,
    port: u16,
}
impl Drop for Peer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Peer {
    fn start(mode: &str) -> Self {
        let project = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let runs = project.join(".cache/trusted-doh/tests");
        std::fs::create_dir_all(&runs).unwrap();
        let root = tempfile::tempdir_in(runs).unwrap();
        let mut child = Command::new("node")
            .arg(project.join("tests/support/doh/server.mjs"))
            .arg(root.path())
            .arg(mode)
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("existing Node runtime starts the TLS fixture");
        let mut port = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut port)
            .unwrap();
        let port = port
            .trim()
            .parse()
            .expect("loopback HTTPS fixture must listen");
        Self { child, root, port }
    }
    fn ca() -> reqwest::Certificate {
        reqwest::Certificate::from_pem(include_bytes!("../../../../tests/support/doh/ca.pem"))
            .unwrap()
    }
    fn upstream(&self) -> Upstream {
        self.upstream_for(
            "doh.orbit.test",
            Client::builder().tls_certs_only([Self::ca()]),
        )
    }
    fn upstream_for(&self, hostname: &str, builder: ClientBuilder) -> Upstream {
        Upstream::build(
            Url::parse(&format!("https://{hostname}:{}/dns-query", self.port)).unwrap(),
            vec![IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)],
            builder,
        )
        .unwrap()
    }
    fn requests(&self) -> Vec<serde_json::Value> {
        std::fs::read_to_string(self.root.path().join("requests.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

#[tokio::test]
async fn bootstrap_uses_only_pinned_addresses_and_never_system_hosts() {
    let bootstrap = BootstrapDns {
        host: "localhost".into(),
        addresses: vec!["203.0.113.9:0".parse().unwrap()],
    };
    assert_eq!(
        bootstrap
            .resolve("localhost".parse().unwrap())
            .await
            .unwrap()
            .collect::<Vec<_>>(),
        ["203.0.113.9:0".parse::<SocketAddr>().unwrap()]
    );
    assert!(
        bootstrap
            .resolve("unknown.orbit.test".parse().unwrap())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn encrypted_lookup_bypasses_localhost_hosts_and_caches_both_families() {
    let peer = Peer::start("answer");
    let dns = TrustedDns::with_upstreams(vec![peer.upstream()]);
    let addresses = dns.lookup("LOCALHOST.").await.unwrap();
    assert_eq!(
        addresses,
        [
            "[2001:db8::77]:0".parse().unwrap(),
            "203.0.113.77:0".parse().unwrap()
        ]
    );
    assert_eq!(dns.lookup("localhost").await.unwrap(), addresses);
    let requests = peer.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests.iter().all(|r| r["sni"] == "doh.orbit.test"));
    for entry in dns.0.cache.lock().unwrap().values_mut() {
        entry.expires = Instant::now() - Duration::from_secs(1);
    }
    dns.lookup("localhost").await.unwrap();
    assert_eq!(peer.requests().len(), 4);
}

#[tokio::test]
async fn primary_transport_or_dns_failure_uses_the_backup() {
    for mode in ["http-fail", "servfail"] {
        let primary = Peer::start(mode);
        let backup = Peer::start("answer");
        let dns = TrustedDns::with_upstreams(vec![primary.upstream(), backup.upstream()]);
        assert_eq!(dns.lookup("localhost").await.unwrap().len(), 2);
        assert_eq!(primary.requests().len(), 2);
        assert_eq!(backup.requests().len(), 2);
    }
}

#[tokio::test]
async fn bad_primary_tls_uses_only_an_authenticated_backup() {
    let peer = Peer::start("answer");
    let dns = TrustedDns::with_upstreams(vec![
        peer.upstream_for(
            "wrong.orbit.test",
            Client::builder().tls_certs_only([Peer::ca()]),
        ),
        peer.upstream(),
    ]);
    assert_eq!(dns.lookup("localhost").await.unwrap().len(), 2);
    assert_eq!(
        peer.requests().len(),
        2,
        "only the authenticated backup receives DNS messages"
    );
}

#[tokio::test]
async fn http_proxy_retains_its_channel_and_remote_target_name() {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let proxy = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = vec![0; 4096];
        let size = stream.read(&mut bytes).await.unwrap();
        let request = String::from_utf8(bytes[..size].to_vec()).unwrap();
        assert!(request.starts_with("CONNECT origin.orbit.test:443 HTTP/1.1\r\n"));
        stream
            .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
            .await
            .unwrap();
    });
    let client = Client::builder()
        .dns_resolver(TrustedDns::unavailable())
        .proxy(reqwest::Proxy::all(format!("http://{address}")).unwrap())
        .timeout(Duration::from_secs(2))
        .build()
        .unwrap();
    let error = client
        .get("https://origin.orbit.test/business")
        .send()
        .await
        .unwrap_err();
    assert!(
        !is_dns_error(&error),
        "the target lookup belongs to the explicitly selected proxy"
    );
    proxy.await.unwrap();
}

#[tokio::test]
async fn all_upstreams_failing_never_falls_back_to_working_os_localhost() {
    let primary = Peer::start("http-fail");
    let backup = Peer::start("servfail");
    let dns = TrustedDns::with_upstreams(vec![primary.upstream(), backup.upstream()]);
    assert!(dns.lookup("localhost").await.is_err());
    assert!(dns.0.cache.lock().unwrap().is_empty());
    assert_eq!(primary.requests().len(), 2);
    assert_eq!(backup.requests().len(), 2);
}

#[tokio::test]
async fn unavailable_ipv6_does_not_prevent_using_ipv4() {
    let peer = Peer::start("v6-fail");
    let dns = TrustedDns::with_upstreams(vec![peer.upstream()]);
    assert_eq!(
        dns.lookup("localhost").await.unwrap(),
        ["203.0.113.77:0".parse().unwrap()]
    );
}

#[tokio::test]
async fn zero_or_http_aged_ttls_are_not_cached() {
    for mode in ["zero-ttl", "aged"] {
        let peer = Peer::start(mode);
        let dns = TrustedDns::with_upstreams(vec![peer.upstream()]);
        dns.lookup("localhost").await.unwrap();
        dns.lookup("localhost").await.unwrap();
        assert_eq!(peer.requests().len(), 4, "{mode}");
        assert!(dns.0.cache.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn authenticated_negative_answers_are_cached_without_overriding_with_backup() {
    let primary = Peer::start("negative");
    let backup = Peer::start("answer");
    let dns = TrustedDns::with_upstreams(vec![primary.upstream(), backup.upstream()]);
    assert!(dns.lookup("localhost").await.is_err());
    assert!(dns.lookup("localhost").await.is_err());
    assert_eq!(primary.requests().len(), 2);
    assert!(backup.requests().is_empty());
    assert_eq!(dns.0.cache.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn redirects_wrong_media_and_oversize_bodies_fail_closed() {
    for mode in ["redirect", "content-type", "oversize"] {
        let peer = Peer::start(mode);
        let dns = TrustedDns::with_upstreams(vec![peer.upstream()]);
        assert!(dns.lookup("localhost").await.is_err(), "{mode}");
        let requests = peer.requests();
        assert_eq!(requests.len(), 2);
        assert!(requests.iter().all(|r| r["path"] == "/dns-query"));
    }
}

#[tokio::test]
async fn resolver_tls_rejects_untrusted_issuers_and_wrong_hostnames() {
    let peer = Peer::start("answer");
    for upstream in [
        peer.upstream_for("doh.orbit.test", Client::builder()),
        peer.upstream_for(
            "wrong.orbit.test",
            Client::builder().tls_certs_only([Peer::ca()]),
        ),
    ] {
        let error = upstream
            .client
            .post(upstream.url.clone())
            .send()
            .await
            .unwrap_err();
        assert!(
            format!("{error:?}")
                .to_ascii_lowercase()
                .contains("certificate"),
            "{error:?}"
        );
    }
    assert!(
        peer.requests().is_empty(),
        "TLS rejects the peer before any DNS message is sent"
    );
}

#[tokio::test]
async fn business_https_uses_resolved_ip_but_verifies_original_hostname_and_sends_once() {
    let peer = Peer::start("answer");
    let dns = TrustedDns::with_upstreams(vec![peer.upstream()]);
    let client = Client::builder()
        .dns_resolver(dns)
        .tls_certs_only([Peer::ca()])
        .no_proxy()
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let response = client
        .post(format!("https://origin.orbit.test:{}/business", peer.port))
        .body("synthetic")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let requests = peer.requests();
    assert_eq!(
        requests.iter().filter(|r| r["path"] == "/business").count(),
        1
    );
    assert!(
        requests
            .iter()
            .any(|r| r["host"] == format!("origin.orbit.test:{}", peer.port))
    );
    assert!(
        client
            .get(format!("https://wrong.orbit.test:{}/business", peer.port))
            .send()
            .await
            .is_err(),
        "business TLS must also keep hostname verification"
    );
    assert_eq!(
        peer.requests()
            .iter()
            .filter(|r| r["path"] == "/business")
            .count(),
        1
    );
}

#[tokio::test]
async fn cache_size_is_bounded() {
    let peer = Peer::start("answer");
    let dns = TrustedDns::with_upstreams(vec![peer.upstream()]);
    for index in 0..MAX_CACHE_ENTRIES {
        dns.0.cache.lock().unwrap().insert(
            (format!("host{index}.test"), RecordType::A),
            CachedAnswer {
                addresses: vec![],
                expires: Instant::now() + Duration::from_secs(300),
            },
        );
    }
    dns.lookup("localhost").await.unwrap();
    assert_eq!(dns.0.cache.lock().unwrap().len(), MAX_CACHE_ENTRIES);
}

#[tokio::test]
async fn slow_upstream_has_a_bounded_deadline_and_uses_backup() {
    let primary = Peer::start("slow");
    let backup = Peer::start("answer");
    let dns = TrustedDns::with_upstreams(vec![primary.upstream(), backup.upstream()]);
    let started = Instant::now();
    assert_eq!(dns.lookup("localhost").await.unwrap().len(), 2);
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(backup.requests().len(), 2);
}

#[tokio::test]
async fn concurrent_cold_lookups_share_queries_and_then_use_the_cache() {
    let peer = Peer::start("delayed");
    let dns = TrustedDns::with_upstreams(vec![peer.upstream()]);
    let mut callers = Vec::new();
    for _ in 0..24 {
        let dns = dns.clone();
        callers.push(tokio::spawn(async move { dns.lookup("localhost").await }));
    }
    for caller in callers {
        assert_eq!(caller.await.unwrap().unwrap().len(), 2);
    }
    assert_eq!(peer.requests().len(), 2, "one query per address family");
    dns.lookup("localhost").await.unwrap();
    assert_eq!(peer.requests().len(), 2, "subsequent lookups use the cache");
    assert!(dns.0.pending.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_stalled_address_family_uses_the_backup_without_losing_either_family() {
    let primary = Peer::start("v6-slow");
    let backup = Peer::start("answer");
    let dns = TrustedDns::with_upstreams(vec![primary.upstream(), backup.upstream()]);
    let started = Instant::now();
    assert_eq!(dns.lookup("localhost").await.unwrap().len(), 2);
    assert!(started.elapsed() < Duration::from_secs(2));
    dns.lookup("localhost").await.unwrap();
    assert_eq!(primary.requests().len(), 2);
    assert_eq!(backup.requests().len(), 1);
}

#[tokio::test]
async fn delayed_ipv4_remains_available_when_fast_ipv6_cannot_connect() {
    let peer = Peer::start("v4-delayed");
    let client = Client::builder()
        .dns_resolver(TrustedDns::with_upstreams(vec![peer.upstream()]))
        .tls_certs_only([Peer::ca()])
        .no_proxy()
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap();
    let response = client
        .get(format!("https://origin.orbit.test:{}/business", peer.port))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(
        peer.requests()
            .iter()
            .filter(|request| request["path"] == "/business")
            .count(),
        1
    );
}

#[tokio::test]
async fn cancelling_a_caller_does_not_cancel_the_shared_lookup_or_cache_fill() {
    let peer = Peer::start("delayed");
    let dns = TrustedDns::with_upstreams(vec![peer.upstream()]);
    let worker = {
        let dns = dns.clone();
        tokio::spawn(async move { dns.lookup("localhost").await })
    };
    tokio::time::timeout(Duration::from_secs(2), async {
        while peer.requests().len() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    worker.abort();
    assert_eq!(dns.lookup("localhost").await.unwrap().len(), 2);
    assert_eq!(peer.requests().len(), 2);
    assert_eq!(dns.0.cache.lock().unwrap().len(), 2);
}

#[tokio::test]
#[ignore = "contacts both public DoH providers using strict TLS and pinned bootstrap addresses"]
async fn public_doh_providers_return_both_address_families() {
    let dns = TrustedDns::new().unwrap();
    for upstream in &dns.0.upstreams {
        for kind in [RecordType::A, RecordType::Aaaa] {
            let answer = upstream
                .query("example.com", kind)
                .await
                .unwrap_or_else(|_| panic!("{} {kind:?} unavailable", upstream.url));
            assert!(!answer.addresses.is_empty());
            eprintln!(
                "{} {kind:?}: strict TLS, pinned bootstrap, {} addresses",
                upstream.url,
                answer.addresses.len()
            );
        }
    }
}
