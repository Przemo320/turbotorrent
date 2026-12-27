use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rand::Rng;
use tokio::net::{lookup_host, UdpSocket};
use tokio::sync::{broadcast, Notify, RwLock};
use tokio::time::timeout;
use tt_bencode::{parse, sha1_bytes, BOwned, BVal};
use tt_proto::{encode_compact_ipv4, parse_compact_ipv4, parse_compact_ipv6};

use crate::tracker::DiscoveryError;

const BOOTSTRAP_ROUTERS: &[&str] = &[
    "router.bittorrent.com:6881",
    "dht.transmissionbt.com:6881",
    "router.utorrent.com:6881",
    "dht.libtorrent.org:25401",
];

pub const KADEMLIA_K: usize = 8;
pub const NUM_BUCKETS: usize = 160;
const REPLACEMENT_CACHE_CAP: usize = 4;
const BUCKET_STALE_DURATION: Duration = Duration::from_secs(15 * 60);
const TOKEN_ROTATION_DURATION: Duration = Duration::from_secs(5 * 60);
const PEER_STORE_TTL: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DhtContact {
    pub id: [u8; 20],
    pub addr: SocketAddr,
}

#[derive(Debug, Clone)]
pub struct DhtRxEvent {
    pub tid: Vec<u8>,
    pub from: SocketAddr,
    pub responder_id: Option<[u8; 20]>,
    pub token: Option<Vec<u8>>,
    pub peers: Vec<SocketAddr>,
    pub nodes: Vec<DhtContact>,
}

/// Simple local registry for tests or embedded DHT responders.
#[allow(dead_code)]
pub type PeerStore = HashMap<[u8; 20], Vec<SocketAddr>>;

/// Rotating SHA-1 DHT write-token manager (rotates every 5 minutes, keeping the
/// previous secret valid for seamless `get_peers` -> `announce_peer` transitions).
#[derive(Debug, Clone)]
pub struct TokenManager {
    current_secret: [u8; 16],
    prev_secret: [u8; 16],
    last_rotated: Instant,
}

impl Default for TokenManager {
    fn default() -> Self {
        Self::new()
    }
}

impl TokenManager {
    pub fn new() -> Self {
        let mut rng = rand::thread_rng();
        let mut current_secret = [0u8; 16];
        let mut prev_secret = [0u8; 16];
        rng.fill(&mut current_secret);
        rng.fill(&mut prev_secret);
        Self {
            current_secret,
            prev_secret,
            last_rotated: Instant::now(),
        }
    }

    pub fn maybe_rotate(&mut self) {
        if self.last_rotated.elapsed() >= TOKEN_ROTATION_DURATION {
            self.force_rotate();
        }
    }

    pub fn force_rotate(&mut self) {
        self.prev_secret = self.current_secret;
        rand::thread_rng().fill(&mut self.current_secret);
        self.last_rotated = Instant::now();
    }

    pub fn token_for(&mut self, ip: IpAddr) -> Vec<u8> {
        self.maybe_rotate();
        compute_ip_token(ip, &self.current_secret).to_vec()
    }

    pub fn validate(&mut self, ip: IpAddr, token: &[u8]) -> bool {
        self.maybe_rotate();
        if token.len() != 8 {
            return false;
        }
        token == compute_ip_token(ip, &self.current_secret)
            || token == compute_ip_token(ip, &self.prev_secret)
    }
}

fn compute_ip_token(ip: IpAddr, secret: &[u8; 16]) -> [u8; 8] {
    let mut buf = Vec::with_capacity(32);
    match ip {
        IpAddr::V4(v4) => buf.extend_from_slice(&v4.octets()),
        IpAddr::V6(v6) => buf.extend_from_slice(&v6.octets()),
    }
    buf.extend_from_slice(secret);
    let digest = sha1_bytes(&buf);
    let mut out = [0u8; 8];
    out.copy_from_slice(&digest[..8]);
    out
}

#[derive(Debug, Clone)]
struct BucketEntry {
    contact: DhtContact,
    last_seen: Instant,
    fail_count: u8,
}

#[derive(Debug, Clone, Default)]
struct KBucket {
    entries: Vec<BucketEntry>,
    replacement_cache: VecDeque<DhtContact>,
}

impl KBucket {
    fn insert(&mut self, contact: DhtContact) {
        let now = Instant::now();
        if let Some(pos) = self.entries.iter().position(|e| e.contact.id == contact.id) {
            let mut entry = self.entries.remove(pos);
            entry.contact.addr = contact.addr;
            entry.last_seen = now;
            entry.fail_count = 0;
            self.entries.push(entry);
            return;
        }
        if self.entries.len() < KADEMLIA_K {
            self.entries.push(BucketEntry {
                contact,
                last_seen: now,
                fail_count: 0,
            });
            return;
        }
        // Replace stale/failing entry when bucket is full
        if let Some(bad_idx) = self
            .entries
            .iter()
            .position(|e| e.fail_count >= 2 || e.last_seen.elapsed() >= BUCKET_STALE_DURATION)
        {
            self.entries.remove(bad_idx);
            self.entries.push(BucketEntry {
                contact,
                last_seen: now,
                fail_count: 0,
            });
            return;
        }
        // Keep fresh entries and store candidate in replacement cache
        if !self.replacement_cache.iter().any(|c| c.id == contact.id) {
            if self.replacement_cache.len() >= REPLACEMENT_CACHE_CAP {
                self.replacement_cache.pop_front();
            }
            self.replacement_cache.push_back(contact);
        }
    }

    fn mark_failed(&mut self, addr: SocketAddr) {
        if let Some(pos) = self.entries.iter().position(|e| e.contact.addr == addr) {
            self.entries[pos].fail_count = self.entries[pos].fail_count.saturating_add(1);
            if self.entries[pos].fail_count >= 3 {
                if let Some(repl) = self.replacement_cache.pop_back() {
                    self.entries.remove(pos);
                    self.entries.push(BucketEntry {
                        contact: repl,
                        last_seen: Instant::now(),
                        fail_count: 0,
                    });
                }
            }
        }
    }
}

/// Full BEP 5 + BEP 32 160-bucket Kademlia routing table (`k = 8`) for IPv4 & IPv6.
#[derive(Debug, Clone)]
pub struct RoutingTable {
    self_id: [u8; 20],
    buckets4: Vec<KBucket>,
    buckets6: Vec<KBucket>,
}

impl RoutingTable {
    pub fn new(self_id: [u8; 20]) -> Self {
        Self {
            self_id,
            buckets4: vec![KBucket::default(); NUM_BUCKETS],
            buckets6: vec![KBucket::default(); NUM_BUCKETS],
        }
    }

    pub fn insert(&mut self, contact: DhtContact) {
        if contact.addr.port() == 0 {
            return;
        }
        let Some(b_idx) = bucket_index(&self.self_id, &contact.id) else {
            return;
        };
        match contact.addr {
            SocketAddr::V4(v4) => {
                if !v4.ip().is_unspecified() {
                    self.buckets4[b_idx].insert(contact);
                }
            }
            SocketAddr::V6(v6) => {
                if !v6.ip().is_unspecified() {
                    self.buckets6[b_idx].insert(contact);
                }
            }
        }
    }

    pub fn mark_failed(&mut self, addr: SocketAddr) {
        let buckets = match addr {
            SocketAddr::V4(_) => &mut self.buckets4,
            SocketAddr::V6(_) => &mut self.buckets6,
        };
        for bucket in buckets.iter_mut() {
            bucket.mark_failed(addr);
        }
    }

    pub fn closest_nodes(&self, target: &[u8; 20], count: usize, ipv6: bool) -> Vec<DhtContact> {
        let buckets = if ipv6 { &self.buckets6 } else { &self.buckets4 };
        let mut all: Vec<([u8; 20], DhtContact)> = buckets
            .iter()
            .flat_map(|b| b.entries.iter())
            .map(|e| (xor_distance(&e.contact.id, target), e.contact))
            .collect();
        all.sort_unstable_by_key(|(d, _)| *d);
        all.into_iter().take(count).map(|(_, c)| c).collect()
    }

    pub fn all_contacts(&self, ipv6: bool) -> Vec<DhtContact> {
        let buckets = if ipv6 { &self.buckets6 } else { &self.buckets4 };
        buckets
            .iter()
            .flat_map(|b| b.entries.iter().map(|e| e.contact))
            .collect()
    }

    pub fn len(&self) -> usize {
        let n4: usize = self.buckets4.iter().map(|b| b.entries.len()).sum();
        let n6: usize = self.buckets6.iter().map(|b| b.entries.len()).sum();
        n4 + n6
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub fn bucket_index(self_id: &[u8; 20], other_id: &[u8; 20]) -> Option<usize> {
    let dist = xor_distance(self_id, other_id);
    for (byte_idx, &b) in dist.iter().enumerate() {
        if b != 0 {
            let idx = byte_idx * 8 + (b.leading_zeros() as usize);
            return Some(idx.min(NUM_BUCKETS - 1));
        }
    }
    None
}

type PeerStoreMap = HashMap<[u8; 20], Vec<(SocketAddr, Instant)>>;

/// Asynchronous BEP 5 Mainline + BEP 32 IPv6 Kademlia DHT node over UDP with:
/// - 160 k-buckets (`k = 8`),
/// - rotating SHA-1 tokens & local `announce_peer` `PeerStore`,
/// - routing table persistence (`dht.dat`),
/// - iterative `get_peers` + `announce_peer`.
#[derive(Clone)]
pub struct DhtNode {
    node_id: [u8; 20],
    socket4: Option<Arc<UdpSocket>>,
    socket6: Option<Arc<UdpSocket>>,
    bound_ip: Option<IpAddr>,
    routing: Arc<RwLock<RoutingTable>>,
    seed_addrs: Arc<RwLock<HashSet<SocketAddr>>>,
    rx_tx: broadcast::Sender<DhtRxEvent>,
    shutdown: Arc<Notify>,
}

impl DhtNode {
    pub async fn bind(port: u16) -> Result<Self, DiscoveryError> {
        Self::bind_with_state(port, None).await
    }

    pub async fn bind_with_state(
        port: u16,
        state_path: Option<&Path>,
    ) -> Result<Self, DiscoveryError> {
        Self::bind_with_state_and_ip(port, state_path, None).await
    }

    /// Bind DHT UDP socket(s), strictly pinning to `bind_ip` when provided so
    /// traffic never falls back onto `0.0.0.0` or the opposite address family.
    pub async fn bind_with_state_and_ip(
        port: u16,
        state_path: Option<&Path>,
        bind_ip: Option<IpAddr>,
    ) -> Result<Self, DiscoveryError> {
        let mut node_id = [0u8; 20];
        rand::thread_rng().fill(&mut node_id);
        let mut loaded_contacts = Vec::new();

        if let Some(p) = state_path {
            if let Ok(raw) = tokio::fs::read(p).await {
                if let Ok(root) = parse(&raw) {
                    if let Some(id_raw) = root.dict_get(b"id").and_then(BVal::as_bytes) {
                        if id_raw.len() == 20 {
                            node_id.copy_from_slice(id_raw);
                        }
                    }
                    if let Some(nodes4) = root.dict_get(b"nodes").and_then(BVal::as_bytes) {
                        loaded_contacts.extend(parse_compact_nodes(nodes4));
                    }
                    if let Some(nodes6) = root.dict_get(b"nodes6").and_then(BVal::as_bytes) {
                        loaded_contacts.extend(parse_compact_nodes6(nodes6));
                    }
                }
            }
        }

        let (socket4, socket6) = match bind_ip {
            None => {
                let addr4 = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port));
                let s4 = match UdpSocket::bind(addr4).await {
                    Ok(s) => s,
                    Err(_) => {
                        UdpSocket::bind(SocketAddr::V4(SocketAddrV4::new(
                            Ipv4Addr::UNSPECIFIED,
                            0,
                        )))
                        .await?
                    }
                };
                let s6 = UdpSocket::bind(SocketAddr::V6(SocketAddrV6::new(
                    Ipv6Addr::UNSPECIFIED,
                    0,
                    0,
                    0,
                )))
                .await
                .ok()
                .map(Arc::new);
                (Some(Arc::new(s4)), s6)
            }
            Some(IpAddr::V4(v4)) => {
                let s4 = match UdpSocket::bind(SocketAddr::V4(SocketAddrV4::new(v4, port))).await {
                    Ok(s) => s,
                    Err(_) => {
                        UdpSocket::bind(SocketAddr::V4(SocketAddrV4::new(v4, 0))).await?
                    }
                };
                (Some(Arc::new(s4)), None)
            }
            Some(IpAddr::V6(v6)) => {
                let s6 = match UdpSocket::bind(SocketAddr::V6(SocketAddrV6::new(v6, port, 0, 0)))
                    .await
                {
                    Ok(s) => s,
                    Err(_) => {
                        UdpSocket::bind(SocketAddr::V6(SocketAddrV6::new(v6, 0, 0, 0))).await?
                    }
                };
                (None, Some(Arc::new(s6)))
            }
        };

        let mut rt = RoutingTable::new(node_id);
        for c in loaded_contacts {
            rt.insert(c);
        }

        let routing = Arc::new(RwLock::new(rt));
        let seed_addrs = Arc::new(RwLock::new(HashSet::new()));
        let tokens = Arc::new(RwLock::new(TokenManager::new()));
        let peer_store: Arc<RwLock<PeerStoreMap>> = Arc::new(RwLock::new(HashMap::new()));
        let (rx_tx, _) = broadcast::channel(512);
        let shutdown = Arc::new(Notify::new());

        if let Some(ref s4) = socket4 {
            spawn_dht_recv_loop(
                Arc::clone(s4),
                node_id,
                Arc::clone(&routing),
                Arc::clone(&tokens),
                Arc::clone(&peer_store),
                rx_tx.clone(),
                Arc::clone(&shutdown),
            );
        }
        if let Some(ref s6) = socket6 {
            spawn_dht_recv_loop(
                Arc::clone(s6),
                node_id,
                Arc::clone(&routing),
                Arc::clone(&tokens),
                Arc::clone(&peer_store),
                rx_tx.clone(),
                Arc::clone(&shutdown),
            );
        }

        Ok(Self {
            node_id,
            socket4,
            socket6,
            bound_ip: bind_ip,
            routing,
            seed_addrs,
            rx_tx,
            shutdown,
        })
    }

    pub fn shutdown(&self) {
        self.shutdown.notify_waiters();
    }

    pub fn bound_ip(&self) -> Option<IpAddr> {
        self.bound_ip
    }

    pub fn local_port(&self) -> u16 {
        self.socket4
            .as_ref()
            .and_then(|s| s.local_addr().ok())
            .or_else(|| self.socket6.as_ref().and_then(|s| s.local_addr().ok()))
            .map(|a| a.port())
            .unwrap_or(0)
    }

    pub fn node_id(&self) -> [u8; 20] {
        self.node_id
    }

    pub fn has_ipv6(&self) -> bool {
        self.socket6.is_some()
    }

    pub async fn add_known_addr(&self, addr: SocketAddr) {
        if addr.port() == 0 {
            return;
        }
        if (addr.is_ipv4() && self.socket4.is_some())
            || (addr.is_ipv6() && self.socket6.is_some())
        {
            self.seed_addrs.write().await.insert(addr);
        }
    }

    pub async fn insert_contact(&self, contact: DhtContact) {
        self.routing.write().await.insert(contact);
    }

    pub async fn closest_contacts(&self, target: &[u8; 20], count: usize, ipv6: bool) -> Vec<DhtContact> {
        self.routing.read().await.closest_nodes(target, count, ipv6)
    }

    pub async fn save_state(&self, path: &Path) -> Result<(), DiscoveryError> {
        if let Some(parent) = path.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        let (nodes4, nodes6) = {
            let rt = self.routing.read().await;
            (rt.all_contacts(false), rt.all_contacts(true))
        };
        let mut root = BOwned::dict();
        root.insert("id", BOwned::Bytes(self.node_id.to_vec()));
        root.insert("nodes", BOwned::Bytes(encode_compact_nodes(&nodes4)));
        root.insert("nodes6", BOwned::Bytes(encode_compact_nodes6(&nodes6)));
        tokio::fs::write(path, root.encode()).await?;
        Ok(())
    }

    pub async fn load_state(&self, path: &Path) -> Result<usize, DiscoveryError> {
        let raw = tokio::fs::read(path).await?;
        let root = parse(&raw)?;
        let mut added = 0usize;
        let mut rt = self.routing.write().await;
        if let Some(n4) = root.dict_get(b"nodes").and_then(BVal::as_bytes) {
            for c in parse_compact_nodes(n4) {
                rt.insert(c);
                added += 1;
            }
        }
        if let Some(n6) = root.dict_get(b"nodes6").and_then(BVal::as_bytes) {
            for c in parse_compact_nodes6(n6) {
                rt.insert(c);
                added += 1;
            }
        }
        Ok(added)
    }

    async fn send_packet(&self, pkt: &[u8], addr: SocketAddr) {
        match addr {
            SocketAddr::V4(_) => {
                if let Some(ref s4) = self.socket4 {
                    let _ = s4.send_to(pkt, addr).await;
                }
            }
            SocketAddr::V6(_) => {
                if let Some(ref s6) = self.socket6 {
                    let _ = s6.send_to(pkt, addr).await;
                }
            }
        }
    }

    pub async fn bootstrap(&self) {
        let mut rx = self.rx_tx.subscribe();
        let tid = b"bs";
        let q = build_find_node_query(tid, &self.node_id, &self.node_id, self.socket6.is_some());

        for router in BOOTSTRAP_ROUTERS {
            if let Ok(Ok(addrs)) = timeout(Duration::from_secs(2), lookup_host(*router)).await {
                for addr in addrs {
                    if (addr.is_ipv4() && self.socket4.is_some())
                        || (addr.is_ipv6() && self.socket6.is_some())
                    {
                        self.seed_addrs.write().await.insert(addr);
                        self.send_packet(&q, addr).await;
                    }
                }
            }
        }

        let deadline = tokio::time::Instant::now() + Duration::from_millis(350);
        let mut nodes_collected = 0usize;
        while let Some(rem) = deadline.checked_duration_since(tokio::time::Instant::now()) {
            if rem.is_zero() || nodes_collected >= 16 {
                break;
            }
            match timeout(rem, rx.recv()).await {
                Ok(Ok(ev)) => {
                    if ev.tid == tid {
                        nodes_collected += ev.nodes.len();
                    }
                }
                Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
                _ => break,
            }
        }
    }

    pub async fn routing_size(&self) -> usize {
        let r = self.routing.read().await.len();
        let s = self.seed_addrs.read().await.len();
        r + s
    }

    /// Iterative BEP 5 `get_peers` lookup without announcing.
    pub async fn lookup_peers(&self, info_hash: [u8; 20]) -> Vec<SocketAddr> {
        self.lookup_and_announce(info_hash, None).await
    }

    /// Iterative BEP 5 + BEP 32 `get_peers` lookup, followed by `announce_peer`
    /// to closest responding nodes that issued a valid write token.
    pub async fn lookup_and_announce(
        &self,
        info_hash: [u8; 20],
        announce_port: Option<u16>,
    ) -> Vec<SocketAddr> {
        let mut rx = self.rx_tx.subscribe();

        let mut ranked_candidates: Vec<([u8; 20], SocketAddr)> = {
            let rt = self.routing.read().await;
            let mut list: Vec<([u8; 20], SocketAddr)> = rt
                .closest_nodes(&info_hash, 64, false)
                .into_iter()
                .chain(rt.closest_nodes(&info_hash, 32, true))
                .map(|c| (xor_distance(&c.id, &info_hash), c.addr))
                .collect();
            let existing: HashSet<SocketAddr> = list.iter().map(|(_, a)| *a).collect();
            for seed in self.seed_addrs.read().await.iter() {
                if !existing.contains(seed) {
                    list.push(([0xFF; 20], *seed));
                }
            }
            list
        };

        if ranked_candidates.is_empty() {
            self.bootstrap().await;
            for seed in self.seed_addrs.read().await.iter() {
                ranked_candidates.push(([0xFF; 20], *seed));
            }
            let rt = self.routing.read().await;
            for c in rt
                .closest_nodes(&info_hash, 64, false)
                .into_iter()
                .chain(rt.closest_nodes(&info_hash, 32, true))
            {
                ranked_candidates.push((xor_distance(&c.id, &info_hash), c.addr));
            }
        }

        let [r0, r1]: [u8; 2] = rand::thread_rng().gen();
        let mut queried = HashSet::new();
        let mut discovered_peers = HashSet::new();
        let mut announce_targets: Vec<([u8; 20], SocketAddr, Vec<u8>)> = Vec::new();

        for round in 0..5u8 {
            ranked_candidates.sort_by_key(|(dist, _)| *dist);
            let mut batch = Vec::with_capacity(16);
            for (_, addr) in &ranked_candidates {
                if !queried.contains(addr) && !batch.contains(addr) {
                    batch.push(*addr);
                    if batch.len() >= 16 {
                        break;
                    }
                }
            }
            if batch.is_empty() {
                break;
            }

            let tid = [b'q', r0, r1, round];
            let pkt = build_get_peers_query(&tid, &self.node_id, &info_hash, self.socket6.is_some());
            let sent_addrs = batch.clone();
            let sent_count = batch.len();
            for addr in batch {
                queried.insert(addr);
                self.send_packet(&pkt, addr).await;
            }

            let deadline = tokio::time::Instant::now() + Duration::from_millis(350);
            let mut responded_addrs = HashSet::new();
            while let Some(rem) = deadline.checked_duration_since(tokio::time::Instant::now()) {
                if rem.is_zero() || responded_addrs.len() >= sent_count || discovered_peers.len() >= 150
                {
                    break;
                }
                match timeout(rem, rx.recv()).await {
                    Ok(Ok(ev)) => {
                        if ev.tid.as_slice() == tid {
                            responded_addrs.insert(ev.from);
                            for p in ev.peers {
                                discovered_peers.insert(p);
                            }
                            if let Some(tok) = ev.token {
                                let dist = ev
                                    .responder_id
                                    .map(|id| xor_distance(&id, &info_hash))
                                    .unwrap_or([0xFE; 20]);
                                announce_targets.push((dist, ev.from, tok));
                            }
                            for c in ev.nodes {
                                if !queried.contains(&c.addr) {
                                    ranked_candidates
                                        .push((xor_distance(&c.id, &info_hash), c.addr));
                                }
                            }
                        }
                    }
                    Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
                    _ => break,
                }
            }

            // Record unanswered contacts as potentially stale in routing table
            if responded_addrs.len() < sent_addrs.len() {
                let mut rt = self.routing.write().await;
                for addr in sent_addrs {
                    if !responded_addrs.contains(&addr) {
                        rt.mark_failed(addr);
                    }
                }
            }

            if discovered_peers.len() >= 150 {
                break;
            }
        }

        if let Some(port) = announce_port.filter(|&p| p > 0) {
            announce_targets.sort_by_key(|(dist, _, _)| *dist);
            let mut announced_addrs = HashSet::new();
            let mut sent_ann = 0usize;
            for (_, addr, tok) in announce_targets {
                if !announced_addrs.insert(addr) {
                    continue;
                }
                let tid = [b'a', r0, r1, sent_ann as u8];
                let pkt = build_announce_peer_query(
                    &tid,
                    &self.node_id,
                    &info_hash,
                    port,
                    &tok,
                    false,
                );
                self.send_packet(&pkt, addr).await;
                sent_ann += 1;
                if sent_ann >= 8 {
                    break;
                }
            }
        }

        discovered_peers.into_iter().collect()
    }
}

fn spawn_dht_recv_loop(
    socket: Arc<UdpSocket>,
    node_id: [u8; 20],
    routing: Arc<RwLock<RoutingTable>>,
    tokens: Arc<RwLock<TokenManager>>,
    peer_store: Arc<RwLock<PeerStoreMap>>,
    rx_tx: broadcast::Sender<DhtRxEvent>,
    shutdown: Arc<Notify>,
) {
    tokio::spawn(async move {
        let mut buf = [0u8; 4096];
        loop {
            let (n, from) = tokio::select! {
                _ = shutdown.notified() => break,
                res = socket.recv_from(&mut buf) => match res {
                    Ok(v) => v,
                    Err(_) => break,
                }
            };
            if let Ok(msg) = parse(&buf[..n]) {
                match msg.dict_get(b"y").and_then(BVal::as_bytes) {
                    Some(b"r") => {
                        let tid = msg
                            .dict_get(b"t")
                            .and_then(BVal::as_bytes)
                            .unwrap_or_default()
                            .to_vec();
                        let mut found_peers = Vec::new();
                        let mut found_nodes = Vec::new();
                        let mut responder_id = None;
                        let mut token = None;
                        if let Some(r) = msg.dict_get(b"r") {
                            if let Some(id_raw) = r.dict_get(b"id").and_then(BVal::as_bytes) {
                                if id_raw.len() == 20 {
                                    let mut id = [0u8; 20];
                                    id.copy_from_slice(id_raw);
                                    responder_id = Some(id);
                                    routing.write().await.insert(DhtContact { id, addr: from });
                                }
                            }
                            if let Some(tok_raw) = r.dict_get(b"token").and_then(BVal::as_bytes) {
                                token = Some(tok_raw.to_vec());
                            }
                            if let Some(vals) = r.dict_get(b"values").and_then(BVal::as_list) {
                                for v in vals {
                                    if let Some(raw) = v.as_bytes() {
                                        if raw.len() == 6 {
                                            found_peers.extend(parse_compact_ipv4(raw));
                                        } else if raw.len() == 18 {
                                            found_peers.extend(parse_compact_ipv6(raw));
                                        }
                                    }
                                }
                            }
                            if let Some(nodes_raw) = r.dict_get(b"nodes").and_then(BVal::as_bytes) {
                                let mut rt = routing.write().await;
                                for c in parse_compact_nodes(nodes_raw) {
                                    rt.insert(c);
                                    found_nodes.push(c);
                                }
                            }
                            if let Some(nodes6_raw) = r.dict_get(b"nodes6").and_then(BVal::as_bytes)
                            {
                                let mut rt = routing.write().await;
                                for c in parse_compact_nodes6(nodes6_raw) {
                                    rt.insert(c);
                                    found_nodes.push(c);
                                }
                            }
                        }
                        let _ = rx_tx.send(DhtRxEvent {
                            tid,
                            from,
                            responder_id,
                            token,
                            peers: found_peers,
                            nodes: found_nodes,
                        });
                    }
                    Some(b"q") => {
                        handle_incoming_query_inner(
                            &socket,
                            &routing,
                            &tokens,
                            &peer_store,
                            node_id,
                            &msg,
                            from,
                        )
                        .await;
                    }
                    _ => {}
                }
            }
        }
    });
}

async fn handle_incoming_query_inner(
    socket: &UdpSocket,
    routing: &RwLock<RoutingTable>,
    tokens: &RwLock<TokenManager>,
    peer_store: &RwLock<PeerStoreMap>,
    node_id: [u8; 20],
    msg: &BVal<'_>,
    from: SocketAddr,
) {
    let Some(tid) = msg.dict_get(b"t").and_then(BVal::as_bytes) else {
        return;
    };
    let Some(q) = msg.dict_get(b"q").and_then(BVal::as_bytes) else {
        return;
    };
    let a = msg.dict_get(b"a");
    if let Some(sender_id) = a
        .and_then(|v| v.dict_get(b"id"))
        .and_then(BVal::as_bytes)
        .filter(|b| b.len() == 20)
    {
        let mut id = [0u8; 20];
        id.copy_from_slice(sender_id);
        routing.write().await.insert(DhtContact { id, addr: from });
    }

    match q {
        b"ping" => {
            let mut r = BOwned::dict();
            r.insert("id", BOwned::Bytes(node_id.to_vec()));
            let pkt = wrap_krpc_response(tid, r);
            let _ = socket.send_to(&pkt, from).await;
        }
        b"find_node" => {
            let mut target = node_id;
            if let Some(t) = a
                .and_then(|v| v.dict_get(b"target"))
                .and_then(BVal::as_bytes)
                .filter(|b| b.len() == 20)
            {
                target.copy_from_slice(t);
            }
            let (want_n4, want_n6) = parse_want_flags(a, from.is_ipv6());
            let rt = routing.read().await;
            let mut r = BOwned::dict();
            r.insert("id", BOwned::Bytes(node_id.to_vec()));
            if want_n4 {
                let c4 = rt.closest_nodes(&target, KADEMLIA_K, false);
                r.insert("nodes", BOwned::Bytes(encode_compact_nodes(&c4)));
            }
            if want_n6 {
                let c6 = rt.closest_nodes(&target, KADEMLIA_K, true);
                r.insert("nodes6", BOwned::Bytes(encode_compact_nodes6(&c6)));
            }
            let pkt = wrap_krpc_response(tid, r);
            let _ = socket.send_to(&pkt, from).await;
        }
        b"get_peers" => {
            let mut ih = node_id;
            if let Some(h) = a
                .and_then(|v| v.dict_get(b"info_hash"))
                .and_then(BVal::as_bytes)
                .filter(|b| b.len() == 20)
            {
                ih.copy_from_slice(h);
            }
            let tok = tokens.write().await.token_for(from.ip());
            let stored: Vec<SocketAddr> = {
                let mut store = peer_store.write().await;
                if let Some(list) = store.get_mut(&ih) {
                    list.retain(|(_, ts)| ts.elapsed() < PEER_STORE_TTL);
                    list.iter().map(|(a, _)| *a).collect()
                } else {
                    Vec::new()
                }
            };

            let (want_n4, want_n6) = parse_want_flags(a, from.is_ipv6());
            let rt = routing.read().await;
            let mut r = BOwned::dict();
            r.insert("id", BOwned::Bytes(node_id.to_vec()));
            r.insert("token", BOwned::Bytes(tok));

            if !stored.is_empty() {
                let mut values = Vec::new();
                for addr in stored.into_iter().take(50) {
                    match addr {
                        SocketAddr::V4(_) => {
                            values.push(BOwned::Bytes(encode_compact_ipv4(&[addr])));
                        }
                        SocketAddr::V6(v6) => {
                            let mut raw = Vec::with_capacity(18);
                            raw.extend_from_slice(&v6.ip().octets());
                            raw.extend_from_slice(&v6.port().to_be_bytes());
                            values.push(BOwned::Bytes(raw));
                        }
                    }
                }
                r.insert("values", BOwned::List(values));
            }
            if want_n4 {
                let c4 = rt.closest_nodes(&ih, KADEMLIA_K, false);
                r.insert("nodes", BOwned::Bytes(encode_compact_nodes(&c4)));
            }
            if want_n6 {
                let c6 = rt.closest_nodes(&ih, KADEMLIA_K, true);
                r.insert("nodes6", BOwned::Bytes(encode_compact_nodes6(&c6)));
            }
            let pkt = wrap_krpc_response(tid, r);
            let _ = socket.send_to(&pkt, from).await;
        }
        b"announce_peer" => {
            let Some(args) = a else {
                return;
            };
            let Some(ih_raw) = args
                .dict_get(b"info_hash")
                .and_then(BVal::as_bytes)
                .filter(|b| b.len() == 20)
            else {
                return;
            };
            let Some(token) = args.dict_get(b"token").and_then(BVal::as_bytes) else {
                let pkt = wrap_krpc_error(tid, 203, "Missing token");
                let _ = socket.send_to(&pkt, from).await;
                return;
            };
            if !tokens.write().await.validate(from.ip(), token) {
                let pkt = wrap_krpc_error(tid, 203, "Invalid token");
                let _ = socket.send_to(&pkt, from).await;
                return;
            }
            let implied = args
                .dict_get(b"implied_port")
                .and_then(BVal::as_u64)
                .unwrap_or(0)
                != 0;
            let port = if implied {
                from.port()
            } else {
                args.dict_get(b"port")
                    .and_then(BVal::as_u64)
                    .and_then(|p| u16::try_from(p).ok())
                    .unwrap_or(0)
            };
            if port > 0 {
                let mut ih = [0u8; 20];
                ih.copy_from_slice(ih_raw);
                let peer_addr = SocketAddr::new(from.ip(), port);
                let mut store = peer_store.write().await;
                let list = store.entry(ih).or_default();
                list.retain(|(existing, ts)| {
                    *existing != peer_addr && ts.elapsed() < PEER_STORE_TTL
                });
                if list.len() >= 200 {
                    list.remove(0);
                }
                list.push((peer_addr, Instant::now()));
            }
            let mut r = BOwned::dict();
            r.insert("id", BOwned::Bytes(node_id.to_vec()));
            let pkt = wrap_krpc_response(tid, r);
            let _ = socket.send_to(&pkt, from).await;
        }
        _ => {}
    }
}

fn parse_want_flags(a: Option<&BVal<'_>>, default_v6: bool) -> (bool, bool) {
    if let Some(want_list) = a
        .and_then(|v| v.dict_get(b"want"))
        .and_then(BVal::as_list)
    {
        let mut n4 = false;
        let mut n6 = false;
        for w in want_list {
            match w.as_bytes() {
                Some(b"n4") => n4 = true,
                Some(b"n6") => n6 = true,
                _ => {}
            }
        }
        if n4 || n6 {
            return (n4, n6);
        }
    }
    (!default_v6, default_v6)
}

pub fn build_ping_query(tid: &[u8], node_id: &[u8; 20]) -> Vec<u8> {
    let mut a = BOwned::dict();
    a.insert("id", BOwned::Bytes(node_id.to_vec()));
    wrap_krpc_query(tid, "ping", a)
}

pub fn build_find_node_query(
    tid: &[u8],
    node_id: &[u8; 20],
    target: &[u8; 20],
    include_v6: bool,
) -> Vec<u8> {
    let mut a = BOwned::dict();
    a.insert("id", BOwned::Bytes(node_id.to_vec()));
    a.insert("target", BOwned::Bytes(target.to_vec()));
    if include_v6 {
        a.insert(
            "want",
            BOwned::List(vec![BOwned::str("n4"), BOwned::str("n6")]),
        );
    }
    wrap_krpc_query(tid, "find_node", a)
}

pub fn build_get_peers_query(
    tid: &[u8],
    node_id: &[u8; 20],
    info_hash: &[u8; 20],
    include_v6: bool,
) -> Vec<u8> {
    let mut a = BOwned::dict();
    a.insert("id", BOwned::Bytes(node_id.to_vec()));
    a.insert("info_hash", BOwned::Bytes(info_hash.to_vec()));
    if include_v6 {
        a.insert(
            "want",
            BOwned::List(vec![BOwned::str("n4"), BOwned::str("n6")]),
        );
    }
    wrap_krpc_query(tid, "get_peers", a)
}

pub fn build_announce_peer_query(
    tid: &[u8],
    node_id: &[u8; 20],
    info_hash: &[u8; 20],
    port: u16,
    token: &[u8],
    implied_port: bool,
) -> Vec<u8> {
    let mut a = BOwned::dict();
    a.insert("id", BOwned::Bytes(node_id.to_vec()));
    a.insert("implied_port", BOwned::Int(if implied_port { 1 } else { 0 }));
    a.insert("info_hash", BOwned::Bytes(info_hash.to_vec()));
    a.insert("port", BOwned::Int(port as i64));
    a.insert("token", BOwned::Bytes(token.to_vec()));
    wrap_krpc_query(tid, "announce_peer", a)
}

fn wrap_krpc_query(tid: &[u8], q: &str, a: BOwned) -> Vec<u8> {
    let mut root = BOwned::dict();
    root.insert("t", BOwned::Bytes(tid.to_vec()));
    root.insert("y", BOwned::str("q"));
    root.insert("q", BOwned::str(q));
    root.insert("a", a);
    root.encode()
}

pub fn wrap_krpc_response(tid: &[u8], r: BOwned) -> Vec<u8> {
    let mut root = BOwned::dict();
    root.insert("t", BOwned::Bytes(tid.to_vec()));
    root.insert("y", BOwned::str("r"));
    root.insert("r", r);
    root.encode()
}

pub fn wrap_krpc_error(tid: &[u8], code: i64, message: &str) -> Vec<u8> {
    let mut root = BOwned::dict();
    root.insert("t", BOwned::Bytes(tid.to_vec()));
    root.insert("y", BOwned::str("e"));
    root.insert(
        "e",
        BOwned::List(vec![BOwned::Int(code), BOwned::str(message)]),
    );
    root.encode()
}

pub fn parse_compact_nodes(raw: &[u8]) -> Vec<DhtContact> {
    raw.as_chunks::<26>()
        .0
        .iter()
        .filter_map(|c| {
            let mut id = [0u8; 20];
            id.copy_from_slice(&c[0..20]);
            let ip = Ipv4Addr::new(c[20], c[21], c[22], c[23]);
            let port = u16::from_be_bytes([c[24], c[25]]);
            if port == 0 || ip.is_unspecified() {
                None
            } else {
                Some(DhtContact {
                    id,
                    addr: SocketAddr::V4(SocketAddrV4::new(ip, port)),
                })
            }
        })
        .collect()
}

pub fn encode_compact_nodes(nodes: &[DhtContact]) -> Vec<u8> {
    let mut out = Vec::with_capacity(nodes.len() * 26);
    for c in nodes {
        if let SocketAddr::V4(v4) = c.addr {
            out.extend_from_slice(&c.id);
            out.extend_from_slice(&v4.ip().octets());
            out.extend_from_slice(&v4.port().to_be_bytes());
        }
    }
    out
}

pub fn parse_compact_nodes6(raw: &[u8]) -> Vec<DhtContact> {
    raw.as_chunks::<38>()
        .0
        .iter()
        .filter_map(|c| {
            let mut id = [0u8; 20];
            id.copy_from_slice(&c[0..20]);
            let mut ip_octets = [0u8; 16];
            ip_octets.copy_from_slice(&c[20..36]);
            let ip = Ipv6Addr::from(ip_octets);
            let port = u16::from_be_bytes([c[36], c[37]]);
            if port == 0 || ip.is_unspecified() {
                None
            } else {
                Some(DhtContact {
                    id,
                    addr: SocketAddr::V6(SocketAddrV6::new(ip, port, 0, 0)),
                })
            }
        })
        .collect()
}

pub fn encode_compact_nodes6(nodes: &[DhtContact]) -> Vec<u8> {
    let mut out = Vec::with_capacity(nodes.len() * 38);
    for c in nodes {
        if let SocketAddr::V6(v6) = c.addr {
            out.extend_from_slice(&c.id);
            out.extend_from_slice(&v6.ip().octets());
            out.extend_from_slice(&v6.port().to_be_bytes());
        }
    }
    out
}

pub fn xor_distance(a: &[u8; 20], b: &[u8; 20]) -> [u8; 20] {
    let mut out = [0u8; 20];
    for i in 0..20 {
        out[i] = a[i] ^ b[i];
    }
    out
}
