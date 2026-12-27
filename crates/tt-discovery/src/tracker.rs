use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rand::Rng;
use reqwest::Client;
use thiserror::Error;
use tokio::net::{lookup_host, UdpSocket};
use tokio::time::timeout;
use tt_bencode::{parse, BVal};
use tt_proto::{parse_compact_ipv4, parse_compact_ipv6};
use url::Url;

const UDP_PROTOCOL_MAGIC: u64 = 0x0417_2710_1980;
const ACTION_CONNECT: u32 = 0;
const ACTION_ANNOUNCE: u32 = 1;
const ACTION_SCRAPE: u32 = 2;
const ACTION_ERROR: u32 = 3;

#[derive(Debug, Error)]
pub enum DiscoveryError {
    #[error("tracker HTTP error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("tracker I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid tracker URL: {0}")]
    InvalidUrl(String),
    #[error("bencode error: {0}")]
    Bencode(#[from] tt_bencode::BencodeError),
    #[error("tracker failure: {0}")]
    TrackerFailure(String),
    #[error("tracker request timed out")]
    Timeout,
    #[error("webseed error: {0}")]
    WebSeed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnounceEvent {
    None = 0,
    Completed = 1,
    Started = 2,
    Stopped = 3,
}

impl AnnounceEvent {
    pub fn as_query_str(self) -> Option<&'static str> {
        match self {
            AnnounceEvent::None => None,
            AnnounceEvent::Completed => Some("completed"),
            AnnounceEvent::Started => Some("started"),
            AnnounceEvent::Stopped => Some("stopped"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct AnnounceParams {
    pub info_hash: [u8; 20],
    pub peer_id: [u8; 20],
    pub port: u16,
    pub uploaded: u64,
    pub downloaded: u64,
    pub left: u64,
    pub num_want: u32,
    pub event: AnnounceEvent,
}

#[derive(Debug, Clone, Default)]
pub struct AnnounceResponse {
    pub interval_secs: u64,
    pub seeders: u32,
    pub leechers: u32,
    pub peers: Vec<SocketAddr>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScrapeResponse {
    pub seeders: u32,
    pub completed: u32,
    pub leechers: u32,
}

#[derive(Clone)]
pub struct TrackerClient {
    http: Client,
    bound_http: Arc<Mutex<Option<(IpAddr, Client)>>>,
}

impl Default for TrackerClient {
    fn default() -> Self {
        Self::new()
    }
}

impl TrackerClient {
    pub fn new() -> Self {
        let http = Client::builder()
            .user_agent("TurboTorrent/1.0.0")
            .redirect(reqwest::redirect::Policy::limited(8))
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            http,
            bound_http: Arc::new(Mutex::new(None)),
        }
    }

    fn http_for_bind(&self, bind_ip: Option<IpAddr>) -> Result<Client, DiscoveryError> {
        let Some(ip) = bind_ip else {
            return Ok(self.http.clone());
        };
        if let Ok(guard) = self.bound_http.lock() {
            if let Some((cached_ip, ref client)) = *guard {
                if cached_ip == ip {
                    return Ok(client.clone());
                }
            }
        }
        let client = Client::builder()
            .user_agent("TurboTorrent/1.0.0")
            .local_address(ip)
            .redirect(reqwest::redirect::Policy::limited(8))
            .timeout(Duration::from_secs(10))
            .build()?;
        if let Ok(mut guard) = self.bound_http.lock() {
            *guard = Some((ip, client.clone()));
        }
        Ok(client)
    }

    pub async fn announce(
        &self,
        tracker_url: &str,
        params: &AnnounceParams,
    ) -> Result<AnnounceResponse, DiscoveryError> {
        self.announce_with_bind(tracker_url, params, None).await
    }

    pub async fn announce_with_bind(
        &self,
        tracker_url: &str,
        params: &AnnounceParams,
        bind_ip: Option<IpAddr>,
    ) -> Result<AnnounceResponse, DiscoveryError> {
        let trimmed = tracker_url.trim();
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            self.announce_http(trimmed, params, bind_ip).await
        } else if trimmed.starts_with("udp://") {
            self.announce_udp(trimmed, params, bind_ip).await
        } else {
            Err(DiscoveryError::InvalidUrl(trimmed.to_string()))
        }
    }

    pub async fn scrape(
        &self,
        tracker_url: &str,
        info_hash: [u8; 20],
    ) -> Result<ScrapeResponse, DiscoveryError> {
        self.scrape_with_bind(tracker_url, info_hash, None).await
    }

    pub async fn scrape_with_bind(
        &self,
        tracker_url: &str,
        info_hash: [u8; 20],
        bind_ip: Option<IpAddr>,
    ) -> Result<ScrapeResponse, DiscoveryError> {
        let trimmed = tracker_url.trim();
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            self.scrape_http(trimmed, info_hash, bind_ip).await
        } else if trimmed.starts_with("udp://") {
            self.scrape_udp(trimmed, info_hash, bind_ip).await
        } else {
            Err(DiscoveryError::InvalidUrl(trimmed.to_string()))
        }
    }

    async fn scrape_http(
        &self,
        tracker_url: &str,
        info_hash: [u8; 20],
        bind_ip: Option<IpAddr>,
    ) -> Result<ScrapeResponse, DiscoveryError> {
        let scrape_base = announce_to_scrape_url(tracker_url).ok_or_else(|| {
            DiscoveryError::InvalidUrl("tracker URL does not support BEP 48 /scrape".into())
        })?;
        let sep = if scrape_base.contains('?') { '&' } else { '?' };
        let full_url = format!("{scrape_base}{sep}info_hash={}", percent_encode_bytes(&info_hash));
        let http = self.http_for_bind(bind_ip)?;
        let resp = http.get(&full_url).send().await?.error_for_status()?;
        let body = resp.bytes().await?;
        parse_http_scrape_body(&body, &info_hash)
    }

    async fn scrape_udp(
        &self,
        tracker_url: &str,
        info_hash: [u8; 20],
        bind_ip: Option<IpAddr>,
    ) -> Result<ScrapeResponse, DiscoveryError> {
        let parsed = Url::parse(tracker_url)
            .map_err(|e| DiscoveryError::InvalidUrl(e.to_string()))?;
        let host = parsed
            .host_str()
            .ok_or_else(|| DiscoveryError::InvalidUrl("missing UDP tracker host".into()))?;
        let port = parsed.port().unwrap_or(6969);
        let (sock, _) = bind_udp_for_tracker(host, port, Duration::from_secs(3), bind_ip).await?;

        let tx_connect: u32 = rand::thread_rng().gen();
        let mut connect_req = [0u8; 16];
        connect_req[0..8].copy_from_slice(&UDP_PROTOCOL_MAGIC.to_be_bytes());
        connect_req[8..12].copy_from_slice(&ACTION_CONNECT.to_be_bytes());
        connect_req[12..16].copy_from_slice(&tx_connect.to_be_bytes());

        sock.send(&connect_req).await?;
        let mut recv_buf = [0u8; 2048];
        let n = timeout(Duration::from_secs(3), sock.recv(&mut recv_buf))
            .await
            .map_err(|_| DiscoveryError::Timeout)??;
        if n < 16 {
            return Err(DiscoveryError::TrackerFailure(
                "short UDP connect response".into(),
            ));
        }
        let action = u32::from_be_bytes(recv_buf[0..4].try_into().unwrap());
        let rx_tx = u32::from_be_bytes(recv_buf[4..8].try_into().unwrap());
        if rx_tx != tx_connect || action != ACTION_CONNECT {
            return Err(DiscoveryError::TrackerFailure(
                "invalid UDP scrape connect response".into(),
            ));
        }
        let connection_id = u64::from_be_bytes(recv_buf[8..16].try_into().unwrap());

        let tx_scrape: u32 = rand::thread_rng().gen();
        let mut req = [0u8; 36];
        req[0..8].copy_from_slice(&connection_id.to_be_bytes());
        req[8..12].copy_from_slice(&ACTION_SCRAPE.to_be_bytes());
        req[12..16].copy_from_slice(&tx_scrape.to_be_bytes());
        req[16..36].copy_from_slice(&info_hash);

        sock.send(&req).await?;
        let n = timeout(Duration::from_secs(3), sock.recv(&mut recv_buf))
            .await
            .map_err(|_| DiscoveryError::Timeout)??;
        if n < 8 {
            return Err(DiscoveryError::TrackerFailure(
                "short UDP scrape response".into(),
            ));
        }
        let action = u32::from_be_bytes(recv_buf[0..4].try_into().unwrap());
        let rx_tx = u32::from_be_bytes(recv_buf[4..8].try_into().unwrap());
        if rx_tx != tx_scrape {
            return Err(DiscoveryError::TrackerFailure(
                "UDP scrape transaction ID mismatch".into(),
            ));
        }
        if action == ACTION_ERROR {
            let msg = String::from_utf8_lossy(&recv_buf[8..n]).into_owned();
            return Err(DiscoveryError::TrackerFailure(msg));
        }
        if action != ACTION_SCRAPE || n < 20 {
            return Err(DiscoveryError::TrackerFailure(
                "malformed UDP scrape response".into(),
            ));
        }

        let seeders = u32::from_be_bytes(recv_buf[8..12].try_into().unwrap());
        let completed = u32::from_be_bytes(recv_buf[12..16].try_into().unwrap());
        let leechers = u32::from_be_bytes(recv_buf[16..20].try_into().unwrap());
        Ok(ScrapeResponse {
            seeders,
            completed,
            leechers,
        })
    }

    async fn announce_http(
        &self,
        tracker_url: &str,
        params: &AnnounceParams,
        bind_ip: Option<IpAddr>,
    ) -> Result<AnnounceResponse, DiscoveryError> {
        let sep = if tracker_url.contains('?') { '&' } else { '?' };
        let mut full_url = format!(
            "{tracker_url}{sep}info_hash={}&peer_id={}&port={}&uploaded={}&downloaded={}&left={}&compact=1&numwant={}",
            percent_encode_bytes(&params.info_hash),
            percent_encode_bytes(&params.peer_id),
            params.port,
            params.uploaded,
            params.downloaded,
            params.left,
            params.num_want,
        );
        if let Some(ev) = params.event.as_query_str() {
            full_url.push_str("&event=");
            full_url.push_str(ev);
        }

        let http = self.http_for_bind(bind_ip)?;
        let resp = http.get(&full_url).send().await?.error_for_status()?;
        let body = resp.bytes().await?;
        parse_http_tracker_body(&body)
    }

    async fn announce_udp(
        &self,
        tracker_url: &str,
        params: &AnnounceParams,
        bind_ip: Option<IpAddr>,
    ) -> Result<AnnounceResponse, DiscoveryError> {
        let parsed = Url::parse(tracker_url)
            .map_err(|e| DiscoveryError::InvalidUrl(e.to_string()))?;
        let host = parsed
            .host_str()
            .ok_or_else(|| DiscoveryError::InvalidUrl("missing UDP tracker host".into()))?;
        let port = parsed.port().unwrap_or(6969);
        let (sock, target) =
            bind_udp_for_tracker(host, port, Duration::from_secs(4), bind_ip).await?;

        // Step 1: BEP 15 Connect
        let tx_connect: u32 = rand::thread_rng().gen();
        let mut connect_req = [0u8; 16];
        connect_req[0..8].copy_from_slice(&UDP_PROTOCOL_MAGIC.to_be_bytes());
        connect_req[8..12].copy_from_slice(&ACTION_CONNECT.to_be_bytes());
        connect_req[12..16].copy_from_slice(&tx_connect.to_be_bytes());

        sock.send(&connect_req).await?;
        let mut recv_buf = vec![0u8; 4096];
        let n = timeout(Duration::from_secs(4), sock.recv(&mut recv_buf))
            .await
            .map_err(|_| DiscoveryError::Timeout)??;
        if n < 16 {
            return Err(DiscoveryError::TrackerFailure(
                "short UDP connect response".into(),
            ));
        }
        let action = u32::from_be_bytes(recv_buf[0..4].try_into().unwrap());
        let rx_tx = u32::from_be_bytes(recv_buf[4..8].try_into().unwrap());
        if rx_tx != tx_connect {
            return Err(DiscoveryError::TrackerFailure(
                "UDP connect transaction ID mismatch".into(),
            ));
        }
        if action == ACTION_ERROR {
            let msg = String::from_utf8_lossy(&recv_buf[8..n]).into_owned();
            return Err(DiscoveryError::TrackerFailure(msg));
        }
        if action != ACTION_CONNECT {
            return Err(DiscoveryError::TrackerFailure(format!(
                "unexpected UDP connect action {action}"
            )));
        }
        let connection_id = u64::from_be_bytes(recv_buf[8..16].try_into().unwrap());

        // Step 2: BEP 15 Announce (98 bytes)
        let tx_ann: u32 = rand::thread_rng().gen();
        let key: u32 = rand::thread_rng().gen();
        let mut ann_req = [0u8; 98];
        ann_req[0..8].copy_from_slice(&connection_id.to_be_bytes());
        ann_req[8..12].copy_from_slice(&ACTION_ANNOUNCE.to_be_bytes());
        ann_req[12..16].copy_from_slice(&tx_ann.to_be_bytes());
        ann_req[16..36].copy_from_slice(&params.info_hash);
        ann_req[36..56].copy_from_slice(&params.peer_id);
        ann_req[56..64].copy_from_slice(&params.downloaded.to_be_bytes());
        ann_req[64..72].copy_from_slice(&params.left.to_be_bytes());
        ann_req[72..80].copy_from_slice(&params.uploaded.to_be_bytes());
        ann_req[80..84].copy_from_slice(&(params.event as u32).to_be_bytes());
        ann_req[84..88].copy_from_slice(&0u32.to_be_bytes()); // IP default = 0
        ann_req[88..92].copy_from_slice(&key.to_be_bytes());
        ann_req[92..96].copy_from_slice(&(params.num_want as i32).to_be_bytes());
        ann_req[96..98].copy_from_slice(&params.port.to_be_bytes());

        sock.send(&ann_req).await?;
        let n = timeout(Duration::from_secs(5), sock.recv(&mut recv_buf))
            .await
            .map_err(|_| DiscoveryError::Timeout)??;
        if n < 8 {
            return Err(DiscoveryError::TrackerFailure(
                "short UDP announce response".into(),
            ));
        }
        let action = u32::from_be_bytes(recv_buf[0..4].try_into().unwrap());
        let rx_tx = u32::from_be_bytes(recv_buf[4..8].try_into().unwrap());
        if rx_tx != tx_ann {
            return Err(DiscoveryError::TrackerFailure(
                "UDP announce transaction ID mismatch".into(),
            ));
        }
        if action == ACTION_ERROR {
            let msg = String::from_utf8_lossy(&recv_buf[8..n]).into_owned();
            return Err(DiscoveryError::TrackerFailure(msg));
        }
        if action != ACTION_ANNOUNCE || n < 20 {
            return Err(DiscoveryError::TrackerFailure(
                "malformed UDP announce response".into(),
            ));
        }

        let interval = u32::from_be_bytes(recv_buf[8..12].try_into().unwrap()) as u64;
        let leechers = u32::from_be_bytes(recv_buf[12..16].try_into().unwrap());
        let seeders = u32::from_be_bytes(recv_buf[16..20].try_into().unwrap());
        let peer_bytes = &recv_buf[20..n];
        let peers = if target.is_ipv6() {
            parse_compact_ipv6(peer_bytes)
        } else {
            parse_compact_ipv4(peer_bytes)
        };

        Ok(AnnounceResponse {
            interval_secs: interval.max(30),
            seeders,
            leechers,
            peers,
        })
    }
}

pub fn parse_http_tracker_body(body: &[u8]) -> Result<AnnounceResponse, DiscoveryError> {
    let val = parse(body)?;
    if let Some(reason) = val.dict_get(b"failure reason").and_then(BVal::as_bytes) {
        return Err(DiscoveryError::TrackerFailure(
            String::from_utf8_lossy(reason).into_owned(),
        ));
    }

    let interval = val
        .dict_get(b"min interval")
        .or_else(|| val.dict_get(b"interval"))
        .and_then(BVal::as_u64)
        .unwrap_or(900)
        .max(15);
    let seeders = val
        .dict_get(b"complete")
        .and_then(BVal::as_u64)
        .unwrap_or(0) as u32;
    let leechers = val
        .dict_get(b"incomplete")
        .and_then(BVal::as_u64)
        .unwrap_or(0) as u32;

    let mut peers = Vec::new();
    if let Some(p_val) = val.dict_get(b"peers") {
        if let Some(compact) = p_val.as_bytes() {
            peers.extend(parse_compact_ipv4(compact));
        } else if let Some(dict_list) = p_val.as_list() {
            for entry in dict_list {
                let ip_opt = entry
                    .dict_get(b"ip")
                    .and_then(BVal::as_str)
                    .and_then(|s| s.parse::<IpAddr>().ok());
                let port_opt = entry
                    .dict_get(b"port")
                    .and_then(BVal::as_u64)
                    .and_then(|p| u16::try_from(p).ok());
                if let (Some(ip), Some(port)) = (ip_opt, port_opt) {
                    if port > 0 {
                        peers.push(SocketAddr::new(ip, port));
                    }
                }
            }
        }
    }
    if let Some(compact6) = val.dict_get(b"peers6").and_then(BVal::as_bytes) {
        peers.extend(parse_compact_ipv6(compact6));
    }

    Ok(AnnounceResponse {
        interval_secs: interval,
        seeders,
        leechers,
        peers,
    })
}

/// Convert an HTTP/HTTPS `/announce` URL to a BEP 48 `/scrape` URL.
pub fn announce_to_scrape_url(tracker_url: &str) -> Option<String> {
    let (base, query) = match tracker_url.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (tracker_url, None),
    };
    let slash_idx = base.rfind('/')?;
    let last_seg = &base[slash_idx + 1..];
    if !last_seg.starts_with("announce") {
        return None;
    }
    let suffix = &last_seg["announce".len()..];
    let replaced = format!("{}/scrape{suffix}", &base[..slash_idx]);
    match query {
        Some(q) => Some(format!("{replaced}?{q}")),
        None => Some(replaced),
    }
}

pub fn parse_http_scrape_body(
    body: &[u8],
    info_hash: &[u8; 20],
) -> Result<ScrapeResponse, DiscoveryError> {
    let val = parse(body)?;
    if let Some(reason) = val.dict_get(b"failure reason").and_then(BVal::as_bytes) {
        return Err(DiscoveryError::TrackerFailure(
            String::from_utf8_lossy(reason).into_owned(),
        ));
    }
    let files = val
        .dict_get(b"files")
        .ok_or_else(|| DiscoveryError::TrackerFailure("missing 'files' in scrape response".into()))?;
    let entry = files
        .dict_get(info_hash.as_slice())
        .or_else(|| {
            if let BVal::Dict(entries) = files {
                entries.first().map(|(_, v, _)| v)
            } else {
                None
            }
        })
        .ok_or_else(|| DiscoveryError::TrackerFailure("info_hash not found in scrape".into()))?;

    let seeders = entry.dict_get(b"complete").and_then(BVal::as_u64).unwrap_or(0) as u32;
    let completed = entry
        .dict_get(b"downloaded")
        .and_then(BVal::as_u64)
        .unwrap_or(0) as u32;
    let leechers = entry
        .dict_get(b"incomplete")
        .and_then(BVal::as_u64)
        .unwrap_or(0) as u32;

    Ok(ScrapeResponse {
        seeders,
        completed,
        leechers,
    })
}

pub fn percent_encode_bytes(raw: &[u8]) -> String {
    let mut out = String::with_capacity(raw.len() * 3);
    for &b in raw {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

async fn bind_udp_for_tracker(
    host: &str,
    port: u16,
    lookup_timeout: Duration,
    bind_ip: Option<IpAddr>,
) -> Result<(UdpSocket, SocketAddr), DiscoveryError> {
    let mut resolved = timeout(lookup_timeout, lookup_host((host, port)))
        .await
        .map_err(|_| DiscoveryError::Timeout)??;
    let target = match bind_ip {
        Some(IpAddr::V4(_)) => resolved.find(|a| a.is_ipv4()),
        Some(IpAddr::V6(_)) => resolved.find(|a| a.is_ipv6()),
        None => resolved.next(),
    }
    .ok_or_else(|| {
        DiscoveryError::InvalidUrl(
            "could not resolve UDP tracker address matching bound interface".into(),
        )
    })?;

    let bind_addr: SocketAddr = match (bind_ip, target) {
        (Some(ip), _) => SocketAddr::new(ip, 0),
        (None, SocketAddr::V4(_)) => SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)),
        (None, SocketAddr::V6(_)) => {
            SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::UNSPECIFIED, 0, 0, 0))
        }
    };
    let sock = UdpSocket::bind(bind_addr).await?;
    sock.connect(target).await?;
    Ok((sock, target))
}
