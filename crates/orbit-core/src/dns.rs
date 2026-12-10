//! Process-local encrypted DNS. Neither lookup nor bootstrap consults OS DNS/hosts.
//! Business HTTP proxy policy remains the responsibility of the consuming client.
mod wire;

use futures_util::StreamExt;
use reqwest::{
    Client, ClientBuilder,
    dns::{Addrs, Name, Resolve, Resolving},
};
use std::{
    collections::HashMap,
    error::Error,
    fmt,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use url::Url;
use wire::{Answer, RecordType};

const QUERY_TIMEOUT: Duration = Duration::from_millis(2500);
const MAX_RESPONSE: usize = 65_535;
const MAX_CACHE_ENTRIES: usize = 256;
const MAX_CACHE_TTL: u32 = 300;

#[derive(Clone)]
pub(crate) struct TrustedDns(Arc<Resolver>);
struct Resolver {
    upstreams: Vec<Upstream>,
    cache: Mutex<HashMap<(String, RecordType), CachedAnswer>>,
}
struct CachedAnswer {
    addresses: Vec<IpAddr>,
    expires: Instant,
}
struct Upstream {
    client: Client,
    url: Url,
}

/// A typed, hostname-free failure survives reqwest/hyper's error source chain.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DnsError;
impl fmt::Display for DnsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("encrypted DNS resolution failed")
    }
}
impl Error for DnsError {}

/// Only the configured resolver identity is permitted. Unexpected names fail
/// closed instead of reaching reqwest's default getaddrinfo implementation.
struct BootstrapDns {
    host: String,
    addresses: Vec<SocketAddr>,
}
impl Resolve for BootstrapDns {
    fn resolve(&self, name: Name) -> Resolving {
        let result = if name.as_str().eq_ignore_ascii_case(&self.host) {
            Ok(Box::new(self.addresses.clone().into_iter()) as Addrs)
        } else {
            Err(Box::new(DnsError) as Box<dyn Error + Send + Sync>)
        };
        Box::pin(std::future::ready(result))
    }
}

impl Upstream {
    fn build(url: Url, addresses: Vec<IpAddr>, builder: ClientBuilder) -> Result<Self, DnsError> {
        let host = url.host_str().ok_or(DnsError)?.to_owned();
        if url.scheme() != "https" || addresses.is_empty() {
            return Err(DnsError);
        }
        let client = builder
            .dns_resolver(BootstrapDns {
                host,
                addresses: addresses
                    .into_iter()
                    .map(|ip| SocketAddr::new(ip, 0))
                    .collect(),
            })
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(2))
            .timeout(QUERY_TIMEOUT)
            .build()
            .map_err(|_| DnsError)?;
        Ok(Self { client, url })
    }

    async fn query(&self, host: &str, kind: RecordType) -> Result<Answer, DnsError> {
        let query = wire::query(host, kind).map_err(|_| DnsError)?;
        let response = self
            .client
            .post(self.url.clone())
            .header(reqwest::header::ACCEPT, "application/dns-message")
            .header(reqwest::header::CONTENT_TYPE, "application/dns-message")
            .body(query)
            .send()
            .await
            .map_err(|_| DnsError)?;
        let media = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next());
        if response.status() != reqwest::StatusCode::OK
            || !media
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("application/dns-message"))
            || response
                .content_length()
                .is_some_and(|len| len > MAX_RESPONSE as u64)
        {
            return Err(DnsError);
        }
        // RFC 8484: HTTP cache age must also reduce the DNS TTL.
        let age = match response.headers().get(reqwest::header::AGE) {
            Some(value) => value
                .to_str()
                .ok()
                .and_then(|v| v.parse::<u32>().ok())
                .ok_or(DnsError)?,
            None => 0,
        };
        let mut body = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|_| DnsError)?;
            if body.len().saturating_add(chunk.len()) > MAX_RESPONSE {
                return Err(DnsError);
            }
            body.extend_from_slice(&chunk);
        }
        let mut answer = wire::answer(&body, host, kind).map_err(|_| DnsError)?;
        answer.ttl = answer.ttl.saturating_sub(age).min(MAX_CACHE_TTL);
        Ok(answer)
    }
}

impl TrustedDns {
    pub(crate) fn new() -> Result<Self, DnsError> {
        // Resolver identities and bootstrap addresses are maintained with releases.
        // The URL retains its hostname for SNI and normal certificate validation.
        let upstreams = [
            (
                "https://cloudflare-dns.com/dns-query",
                &[
                    "1.1.1.1",
                    "1.0.0.1",
                    "2606:4700:4700::1111",
                    "2606:4700:4700::1001",
                ][..],
            ),
            (
                "https://dns.google/dns-query",
                &[
                    "8.8.8.8",
                    "8.8.4.4",
                    "2001:4860:4860::8888",
                    "2001:4860:4860::8844",
                ][..],
            ),
        ]
        .into_iter()
        .map(|(url, addresses)| {
            let url = Url::parse(url).map_err(|_| DnsError)?;
            let addresses = addresses
                .iter()
                .map(|ip| ip.parse().map_err(|_| DnsError))
                .collect::<Result<Vec<_>, _>>()?;
            Upstream::build(url, addresses, Client::builder())
        })
        .collect::<Result<Vec<_>, _>>()?;
        Ok(Self::with_upstreams(upstreams))
    }

    fn with_upstreams(upstreams: Vec<Upstream>) -> Self {
        Self(Arc::new(Resolver {
            upstreams,
            cache: Mutex::new(HashMap::new()),
        }))
    }

    #[cfg(test)]
    pub(crate) fn unavailable() -> Self {
        Self::with_upstreams(Vec::new())
    }

    async fn family(&self, host: &str, kind: RecordType) -> Result<Vec<IpAddr>, DnsError> {
        let key = (host.to_owned(), kind);
        if let Some(hit) = self
            .0
            .cache
            .lock()
            .map_err(|_| DnsError)?
            .get(&key)
            .filter(|hit| hit.expires > Instant::now())
        {
            return Ok(hit.addresses.clone());
        }
        for upstream in &self.0.upstreams {
            let started = Instant::now();
            let Ok(answer) = upstream.query(host, kind).await else {
                continue;
            };
            let expires = started + Duration::from_secs(u64::from(answer.ttl));
            if expires > Instant::now() {
                let mut cache = self.0.cache.lock().map_err(|_| DnsError)?;
                cache.retain(|_, entry| entry.expires > Instant::now());
                if cache.len() >= MAX_CACHE_ENTRIES {
                    if let Some(oldest) = cache
                        .iter()
                        .min_by_key(|(_, entry)| entry.expires)
                        .map(|(key, _)| key.clone())
                    {
                        cache.remove(&oldest);
                    }
                }
                cache.insert(
                    key,
                    CachedAnswer {
                        addresses: answer.addresses.clone(),
                        expires,
                    },
                );
            }
            // Authenticated NXDOMAIN/NODATA is a valid empty answer, not a
            // transport failure to override by consulting another provider.
            return Ok(answer.addresses);
        }
        Err(DnsError)
    }

    async fn lookup(&self, host: &str) -> Result<Vec<SocketAddr>, DnsError> {
        let host = wire::hostname(host).map_err(|_| DnsError)?;
        let (v4, v6) = tokio::join!(
            self.family(&host, RecordType::A),
            self.family(&host, RecordType::Aaaa)
        );
        // A failure of one address family must not prevent using the other.
        let addresses: Vec<_> = v6
            .into_iter()
            .chain(v4)
            .flatten()
            .map(|ip| SocketAddr::new(ip, 0))
            .collect();
        if addresses.is_empty() {
            Err(DnsError)
        } else {
            Ok(addresses)
        }
    }
}
impl Resolve for TrustedDns {
    fn resolve(&self, name: Name) -> Resolving {
        let this = self.clone();
        Box::pin(async move {
            this.lookup(name.as_str())
                .await
                .map(|addresses| Box::new(addresses.into_iter()) as Addrs)
                .map_err(|error| Box::new(error) as Box<dyn Error + Send + Sync>)
        })
    }
}

pub(crate) fn is_dns_error(error: &(dyn Error + 'static)) -> bool {
    let mut cause = Some(error);
    while let Some(error) = cause {
        if error.is::<DnsError>() {
            return true;
        }
        cause = error.source();
    }
    false
}

#[cfg(test)]
mod tests;
