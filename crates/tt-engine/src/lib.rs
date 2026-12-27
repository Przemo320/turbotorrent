pub mod ip_filter;
pub mod logs;
pub mod net_if;
pub mod picker;
pub mod rss;
pub mod search;
pub mod session;
pub mod types;

pub use ip_filter::*;
pub use logs::*;
pub use net_if::*;
pub use picker::*;
pub use rss::*;
pub use search::*;
pub use session::*;
pub use types::*;

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering as AtomicOrdering};
use std::sync::{Arc, RwLock as StdRwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rand::Rng;
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;
use tokio::sync::{broadcast, mpsc, oneshot, Mutex, Notify, RwLock};
use tokio::time::timeout;
use tt_discovery::{
    DhtNode, LpdService, NatMapper, TrackerClient, UtpMultiplexer, WebSeedClient,
};
use tt_proto::{
    accept_plain_or_mse, create_torrent_from_path, CreateTorrentSpec, Handshake, MagnetUri,
    TorrentMeta, HANDSHAKE_LEN,
};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct PersistedSession {
    info_hash_hex: String,
    #[serde(default)]
    magnet_uri: String,
    #[serde(default)]
    has_torrent_file: bool,
    download_dir: String,
    #[serde(default)]
    selected_files: Option<Vec<usize>>,
    #[serde(default)]
    file_priorities: Option<Vec<u8>>,
    #[serde(default)]
    sequential: bool,
    #[serde(default)]
    paused: bool,
    #[serde(default)]
    added_at_unix: u64,
    #[serde(default)]
    max_download_kbps: u64,
    #[serde(default)]
    max_upload_kbps: u64,
    #[serde(default)]
    ratio_limit: Option<f64>,
    #[serde(default)]
    seeding_time_limit_mins: Option<u64>,
    #[serde(default)]
    seeded_seconds: u64,
    #[serde(default)]
    super_seeding: bool,
    #[serde(default)]
    category: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    final_download_dir: String,
}

/// Main multi-torrent BitTorrent engine managing TCP/MSE & uTP listeners, UPnP/NAT-PMP,
/// DHT, LPD, trackers, WebSeeds, IP filtering, VPN kill-switch, queue manager, RSS, and 500ms telemetry.
#[derive(Clone)]
pub struct TorrentEngine {
    inner: Arc<EngineInner>,
}

struct EngineInner {
    peer_id: [u8; 20],
    torrents_dir: PathBuf,
    sessions_path: PathBuf,
    config_path: PathBuf,
    dht_state_path: PathBuf,
    categories_path: PathBuf,
    config: RwLock<EngineConfig>,
    ip_filter: RwLock<Arc<IpFilter>>,
    banned_ips: Arc<StdRwLock<HashSet<IpAddr>>>,
    categories: RwLock<Vec<CategoryConfig>>,
    sessions: RwLock<HashMap<[u8; 20], TorrentHandle>>,
    order: RwLock<Vec<[u8; 20]>>,
    persisted: RwLock<Vec<PersistedSession>>,
    tracker_client: TrackerClient,
    webseed_client: WebSeedClient,
    dht: Arc<StdRwLock<Option<DhtNode>>>,
    nat: NatMapper,
    lpd: Arc<StdRwLock<Option<LpdService>>>,
    utp: Arc<StdRwLock<Option<UtpMultiplexer>>>,
    net_stop: Mutex<Option<Arc<Notify>>>,
    rebind_lock: Mutex<()>,
    limiter: Arc<SharedBandwidthLimiter>,
    rss: Arc<RssManager>,
    search: Arc<SearchManager>,
    ws_tx: broadcast::Sender<WsSnapshot>,
    actual_listen_port: AtomicU16,
    killswitch_active: AtomicBool,
    bound_ip_cache: StdRwLock<Option<IpAddr>>,
}

fn read_std_opt<T: Clone>(lock: &StdRwLock<Option<T>>) -> Option<T> {
    lock.read().ok().and_then(|g| g.clone())
}

fn is_loopback_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    let after_scheme = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .unwrap_or(trimmed);
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    let host = if authority.starts_with('[') {
        authority
            .split(']')
            .next()
            .unwrap_or("")
            .trim_start_matches('[')
    } else {
        authority.split(':').next().unwrap_or("")
    };
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

fn build_http_client(
    url: &str,
    bind_ip: Option<IpAddr>,
    killswitch: bool,
    timeout_dur: Duration,
) -> Result<reqwest::Client, EngineError> {
    let loopback = is_loopback_url(url);
    if killswitch && !loopback {
        return Err(EngineError::InvalidRequest(
            "Blokada VPN aktywna — wybrany interfejs sieciowy jest odłączony".into(),
        ));
    }
    let mut builder = reqwest::Client::builder()
        .user_agent("TurboTorrent/1.0.0")
        .timeout(timeout_dur);
    if !loopback {
        if let Some(ip) = bind_ip {
            builder = builder.local_address(ip);
        }
    }
    builder
        .build()
        .map_err(|e| EngineError::InvalidRequest(e.to_string()))
}

async fn bind_tcp_listener(
    preferred_port: u16,
    bind_ip: Option<IpAddr>,
    allow_ephemeral_fallback: bool,
) -> Result<TcpListener, EngineError> {
    let target_ip = bind_ip.unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    match TcpListener::bind(SocketAddr::new(target_ip, preferred_port)).await {
        Ok(l) => Ok(l),
        Err(e) => {
            if allow_ephemeral_fallback || preferred_port == 0 {
                TcpListener::bind(SocketAddr::new(target_ip, 0))
                    .await
                    .map_err(EngineError::Io)
            } else {
                Err(EngineError::InvalidRequest(format!(
                    "Nie udało się zbindować portu {preferred_port} na {}: {e}",
                    target_ip
                )))
            }
        }
    }
}

impl TorrentEngine {
    pub async fn start(config_dir: Option<PathBuf>) -> Result<Self, EngineError> {
        let cfg_dir = config_dir.unwrap_or_else(|| {
            default_downloads_dir()
                .parent()
                .map(|p| p.join(".turbotorrent"))
                .unwrap_or_else(|| std::env::temp_dir().join(".turbotorrent"))
        });
        let torrents_dir = cfg_dir.join("torrents");
        let _ = std::fs::create_dir_all(&torrents_dir);
        let config_path = cfg_dir.join("config.json");
        let sessions_path = cfg_dir.join("sessions.json");
        let dht_state_path = cfg_dir.join("dht.dat");
        let categories_path = cfg_dir.join("categories.json");
        let rss_path = cfg_dir.join("rss.json");
        let search_path = cfg_dir.join("search_providers.json");

        let mut config: EngineConfig = std::fs::read(&config_path)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();

        let categories: Vec<CategoryConfig> = std::fs::read(&categories_path)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();

        let _ = std::fs::create_dir_all(&config.download_dir);

        let mut peer_id = *b"-TT0130-000000000000";
        rand::thread_rng().fill(&mut peer_id[8..20]);

        let (init_bound_ip, init_killswitch) = evaluate_interface_binding(&config.bind_interface);
        let ip_filter = Arc::new(IpFilter::parse(&config.ip_blocklist_text));
        let banned_ips = Arc::new(StdRwLock::new(HashSet::new()));
        let limiter = Arc::new(SharedBandwidthLimiter::new(
            config.max_download_kbps,
            config.max_upload_kbps,
        ));
        let (ws_tx, _) = broadcast::channel(64);
        let rss = Arc::new(RssManager::load(rss_path));
        let search = Arc::new(SearchManager::load(search_path));
        let nat = NatMapper::new();

        let inner = Arc::new(EngineInner {
            peer_id,
            torrents_dir,
            sessions_path,
            config_path,
            dht_state_path: dht_state_path.clone(),
            categories_path,
            config: RwLock::new(config.clone()),
            ip_filter: RwLock::new(ip_filter),
            banned_ips,
            categories: RwLock::new(categories),
            sessions: RwLock::new(HashMap::new()),
            order: RwLock::new(Vec::new()),
            persisted: RwLock::new(Vec::new()),
            tracker_client: TrackerClient::new(),
            webseed_client: WebSeedClient::new(),
            dht: Arc::new(StdRwLock::new(None)),
            nat,
            lpd: Arc::new(StdRwLock::new(None)),
            utp: Arc::new(StdRwLock::new(None)),
            net_stop: Mutex::new(None),
            rebind_lock: Mutex::new(()),
            limiter,
            rss,
            search,
            ws_tx,
            actual_listen_port: AtomicU16::new(config.listen_port),
            killswitch_active: AtomicBool::new(init_killswitch),
            bound_ip_cache: StdRwLock::new(init_bound_ip),
        });

        let engine = Self { inner };
        let actual_listen_port = engine
            .bind_network_listeners(&config, init_bound_ip, init_killswitch, true)
            .await?;
        config.listen_port = actual_listen_port;
        *engine.inner.config.write().await = config.clone();

        if init_killswitch {
            crate::logs::push_log(
                "WARN",
                "vpn",
                format!(
                    "Silnik uruchomiony z aktywną blokadą VPN — oczekiwanie na interfejs „{}”",
                    config.bind_interface
                ),
            );
        } else {
            crate::logs::push_log(
                "INFO",
                "engine",
                format!("Silnik TurboTorrent uruchomiony na porcie {actual_listen_port}"),
            );
        }

        engine.spawn_telemetry_broadcaster();
        engine.spawn_background_maintenance();
        engine.restore_persisted_sessions().await;
        engine.reconcile_queue().await;
        Ok(engine)
    }

    async fn bind_network_listeners(
        &self,
        cfg: &EngineConfig,
        bound_ip: Option<IpAddr>,
        killswitch: bool,
        allow_ephemeral_fallback: bool,
    ) -> Result<u16, EngineError> {
        let _guard = self.inner.rebind_lock.lock().await;

        // Shut down existing network listeners cleanly before binding new sockets.
        if let Some(prev_stop) = self.inner.net_stop.lock().await.take() {
            prev_stop.notify_waiters();
        }
        if let Some(prev_utp) = self.inner.utp.write().ok().and_then(|mut g| g.take()) {
            prev_utp.shutdown();
        }
        if let Some(prev_lpd) = self.inner.lpd.write().ok().and_then(|mut g| g.take()) {
            prev_lpd.shutdown();
        }
        if let Some(prev_dht) = self.inner.dht.write().ok().and_then(|mut g| g.take()) {
            let _ = prev_dht.save_state(&self.inner.dht_state_path).await;
            prev_dht.shutdown();
        }
        let _ = self.inner.nat.unmap_ports().await;

        if killswitch {
            self.inner
                .actual_listen_port
                .store(cfg.listen_port, AtomicOrdering::Relaxed);
            return Ok(cfg.listen_port);
        }

        let listener =
            bind_tcp_listener(cfg.listen_port, bound_ip, allow_ephemeral_fallback).await?;
        let actual_port = listener.local_addr()?.port();
        self.inner
            .actual_listen_port
            .store(actual_port, AtomicOrdering::Relaxed);

        let stop_notify = Arc::new(Notify::new());
        *self.inner.net_stop.lock().await = Some(Arc::clone(&stop_notify));

        let dht = if cfg.enable_dht {
            DhtNode::bind_with_state_and_ip(0, Some(&self.inner.dht_state_path), bound_ip)
                .await
                .ok()
        } else {
            None
        };
        if let Ok(mut g) = self.inner.dht.write() {
            *g = dht.clone();
        }
        if let Some(dht_bg) = dht {
            let save_path = self.inner.dht_state_path.clone();
            let stop_dht = Arc::clone(&stop_notify);
            tokio::spawn(async move {
                dht_bg.bootstrap().await;
                let _ = dht_bg.save_state(&save_path).await;
                let mut interval = tokio::time::interval(Duration::from_secs(60));
                interval.tick().await;
                loop {
                    tokio::select! {
                        _ = stop_dht.notified() => break,
                        _ = interval.tick() => {
                            let _ = dht_bg.save_state(&save_path).await;
                        }
                    }
                }
            });
        }

        let (lpd_tx, mut lpd_rx) = mpsc::channel::<([u8; 20], SocketAddr)>(256);
        let lpd = if cfg.enable_lpd {
            Some(LpdService::start_on(bound_ip, lpd_tx).await)
        } else {
            None
        };
        if let Ok(mut g) = self.inner.lpd.write() {
            *g = lpd;
        }
        if cfg.enable_lpd {
            let lpd_inner = Arc::clone(&self.inner);
            let stop_lpd = Arc::clone(&stop_notify);
            tokio::spawn(async move {
                loop {
                    let msg = tokio::select! {
                        _ = stop_lpd.notified() => break,
                        res = lpd_rx.recv() => res,
                    };
                    let Some((ih, addr)) = msg else { break; };
                    if lpd_inner
                        .killswitch_active
                        .load(AtomicOrdering::Relaxed)
                    {
                        continue;
                    }
                    if let Some(handle) = lpd_inner.sessions.read().await.get(&ih).cloned() {
                        handle
                            .send(SessionCommand::InjectPeers {
                                peers: vec![addr],
                                source: "LPD (LAN)".into(),
                            })
                            .await;
                    }
                }
            });
        }

        let (utp_in_tx, mut utp_in_rx) =
            mpsc::channel::<(tokio::io::DuplexStream, SocketAddr)>(128);
        let utp = if cfg.enable_utp {
            UtpMultiplexer::bind_on(actual_port, bound_ip, utp_in_tx).await
        } else {
            None
        };
        if let Ok(mut g) = self.inner.utp.write() {
            *g = utp;
        }
        if cfg.enable_utp {
            let utp_inner = Arc::clone(&self.inner);
            let stop_utp = Arc::clone(&stop_notify);
            tokio::spawn(async move {
                loop {
                    let item = tokio::select! {
                        _ = stop_utp.notified() => break,
                        res = utp_in_rx.recv() => res,
                    };
                    let Some((stream, addr)) = item else { break; };
                    let eng = Arc::clone(&utp_inner);
                    tokio::spawn(async move {
                        if eng.killswitch_active.load(AtomicOrdering::Relaxed) {
                            return;
                        }
                        let cfg = eng.config.read().await.clone();
                        let banned = eng
                            .banned_ips
                            .read()
                            .map(|b| b.contains(&addr.ip()))
                            .unwrap_or(false);
                        if banned
                            || (cfg.enable_ip_filter
                                && eng.ip_filter.read().await.is_blocked(addr.ip()))
                        {
                            return;
                        }
                        let known_hashes: Vec<[u8; 20]> =
                            eng.sessions.read().await.keys().copied().collect();
                        let Ok(Ok((mut peer_stream, mse_hash))) =
                            timeout(Duration::from_secs(5), accept_plain_or_mse(stream, &known_hashes))
                                .await
                        else {
                            return;
                        };
                        if cfg.require_encryption && mse_hash.is_none() {
                            return;
                        }
                        let mut hs_buf = [0u8; HANDSHAKE_LEN];
                        let Ok(Ok(_)) =
                            timeout(Duration::from_secs(5), peer_stream.read_exact(&mut hs_buf))
                                .await
                        else {
                            return;
                        };
                        let Ok(remote_hs) = Handshake::from_bytes(&hs_buf) else {
                            return;
                        };
                        if remote_hs.peer_id == eng.peer_id {
                            return;
                        }
                        if let Some(handle) =
                            eng.sessions.read().await.get(&remote_hs.info_hash).cloned()
                        {
                            let src = match peer_stream {
                                tt_proto::PeerStream::Mse { .. } => {
                                    "incoming (uTP MSE)".to_string()
                                }
                                _ => "incoming (uTP)".to_string(),
                            };
                            handle
                                .send(SessionCommand::AddIncomingPeer {
                                    stream: Box::new(peer_stream),
                                    addr,
                                    remote_hs,
                                    source: src,
                                })
                                .await;
                        }
                    });
                }
            });
        }

        if cfg.enable_upnp && cfg.bind_interface.trim().is_empty() {
            let nat_bg = self.inner.nat.clone();
            tokio::spawn(async move {
                let _ = nat_bg.map_port(actual_port).await;
            });
        }

        self.spawn_inbound_accept_loop(listener, stop_notify);
        Ok(actual_port)
    }

    async fn save_persisted_sessions(&self) {
        let list = self.inner.persisted.read().await.clone();
        if let Ok(json) = serde_json::to_vec_pretty(&list) {
            let _ = tokio::fs::write(&self.inner.sessions_path, json).await;
        }
    }

    async fn restore_persisted_sessions(&self) {
        let Ok(raw) = tokio::fs::read(&self.inner.sessions_path).await else {
            return;
        };
        let Ok(items) = serde_json::from_slice::<Vec<PersistedSession>>(&raw) else {
            return;
        };
        let cfg = self.inner.config.read().await.clone();
        let ip_filter = self.inner.ip_filter.read().await.clone();
        let (bound_ip, ks) = evaluate_interface_binding(&cfg.bind_interface);

        for item in items {
            let Ok(ih) = parse_id_hex(&item.info_hash_hex) else {
                continue;
            };
            if self.inner.sessions.read().await.contains_key(&ih) {
                continue;
            }
            let target_dir = PathBuf::from(&item.download_dir);
            let _ = tokio::fs::create_dir_all(&target_dir).await;

            let torrent_path = self
                .inner
                .torrents_dir
                .join(format!("{}.torrent", item.info_hash_hex));
            let info_path = self
                .inner
                .torrents_dir
                .join(format!("{}.info", item.info_hash_hex));

            let mut meta_opt: Option<Arc<TorrentMeta>> = None;
            let mut magnet_opt: Option<MagnetUri> = None;

            if let Ok(t_bytes) = tokio::fs::read(&torrent_path).await {
                if let Ok(m) = TorrentMeta::from_torrent_bytes(&t_bytes) {
                    meta_opt = Some(Arc::new(m));
                }
            }
            if meta_opt.is_none() {
                let mag_parsed = if !item.magnet_uri.is_empty() {
                    MagnetUri::parse(&item.magnet_uri).ok()
                } else {
                    None
                };
                if let Ok(raw_info) = tokio::fs::read(&info_path).await {
                    let trs = mag_parsed
                        .as_ref()
                        .map(|m| m.trackers.clone())
                        .unwrap_or_default();
                    let ws = mag_parsed
                        .as_ref()
                        .map(|m| m.web_seeds.clone())
                        .unwrap_or_default();
                    if let Ok(m) = TorrentMeta::from_info_bytes(&raw_info, Some(ih), trs, ws) {
                        meta_opt = Some(Arc::new(m));
                    }
                }
                if meta_opt.is_none() {
                    magnet_opt = mag_parsed;
                }
            }

            if meta_opt.is_none() && magnet_opt.is_none() {
                continue;
            }

            if let Ok(handle) = spawn_torrent_session(SessionSpawnArgs {
                meta: meta_opt,
                magnet: magnet_opt,
                download_dir: target_dir,
                peer_id: self.inner.peer_id,
                config: cfg.clone(),
                selected_files: item.selected_files.clone(),
                file_priorities: item.file_priorities.clone(),
                sequential: item.sequential,
                initial_paused: item.paused,
                initial_queued: false,
                max_download_kbps: item.max_download_kbps,
                max_upload_kbps: item.max_upload_kbps,
                ratio_limit: item.ratio_limit,
                seeding_time_limit_mins: item.seeding_time_limit_mins,
                seeded_seconds: item.seeded_seconds,
                super_seeding: item.super_seeding,
                category: item.category.clone(),
                tags: item.tags.clone(),
                torrents_cache_dir: Some(self.inner.torrents_dir.clone()),
                tracker_client: self.inner.tracker_client.clone(),
                dht: Arc::clone(&self.inner.dht),
                lpd: Arc::clone(&self.inner.lpd),
                utp: Arc::clone(&self.inner.utp),
                webseed_client: self.inner.webseed_client.clone(),
                limiter: Arc::clone(&self.inner.limiter),
                ip_filter: Arc::clone(&ip_filter),
                banned_ips: Arc::clone(&self.inner.banned_ips),
                initial_bound_ip: bound_ip,
                initial_killswitch: ks,
            })
            .await
            {
                self.inner.sessions.write().await.insert(ih, handle);
                self.inner.order.write().await.push(ih);
                self.inner.persisted.write().await.push(item);
            }
        }
    }

    pub fn listen_port(&self) -> u16 {
        self.inner.actual_listen_port.load(AtomicOrdering::Relaxed)
    }

    pub fn subscribe_ws(&self) -> broadcast::Receiver<WsSnapshot> {
        self.inner.ws_tx.subscribe()
    }

    pub async fn get_config(&self) -> EngineConfig {
        self.inner.config.read().await.clone()
    }

    pub async fn update_config(&self, mut new_cfg: EngineConfig) -> Result<EngineConfig, EngineError> {
        new_cfg.max_peers_per_torrent = new_cfg.max_peers_per_torrent.clamp(10, 2000);
        new_cfg.write_cache_mb = new_cfg.write_cache_mb.clamp(8, 2048);
        new_cfg.scheduler_start_hour = new_cfg.scheduler_start_hour.min(23);
        new_cfg.scheduler_end_hour = new_cfg.scheduler_end_hour.min(23);
        let _ = std::fs::create_dir_all(&new_cfg.download_dir);

        let old_cfg = self.inner.config.read().await.clone();
        let prev_ip = read_std_opt(&self.inner.bound_ip_cache);
        let prev_port = self.listen_port();
        let (bound_ip, killswitch) = evaluate_interface_binding(&new_cfg.bind_interface);

        let needs_rebind = new_cfg.listen_port != prev_port
            || bound_ip != prev_ip
            || killswitch != self.inner.killswitch_active.load(AtomicOrdering::Relaxed)
            || new_cfg.bind_interface != old_cfg.bind_interface
            || new_cfg.enable_dht != old_cfg.enable_dht
            || new_cfg.enable_lpd != old_cfg.enable_lpd
            || new_cfg.enable_utp != old_cfg.enable_utp
            || new_cfg.enable_upnp != old_cfg.enable_upnp;

        if needs_rebind {
            let actual_port = self
                .bind_network_listeners(&new_cfg, bound_ip, killswitch, false)
                .await?;
            new_cfg.listen_port = actual_port;
        }

        let new_filter = Arc::new(IpFilter::parse(&new_cfg.ip_blocklist_text));
        *self.inner.ip_filter.write().await = Arc::clone(&new_filter);

        let (dl, ul) = effective_limits(&new_cfg);
        self.inner.limiter.update_limits(dl, ul);

        self.inner
            .killswitch_active
            .store(killswitch, AtomicOrdering::Relaxed);
        if let Ok(mut g) = self.inner.bound_ip_cache.write() {
            *g = bound_ip;
        }

        {
            let mut guard = self.inner.config.write().await;
            *guard = new_cfg.clone();
        }
        if let Ok(json) = serde_json::to_vec_pretty(&new_cfg) {
            let _ = tokio::fs::write(&self.inner.config_path, json).await;
        }

        let sessions: Vec<TorrentHandle> =
            self.inner.sessions.read().await.values().cloned().collect();
        for s in sessions {
            s.send(SessionCommand::UpdateIpFilter(Arc::clone(&new_filter)))
                .await;
            s.send(SessionCommand::SetKillSwitch {
                active: killswitch,
                bound_ip,
            })
            .await;
            s.send(SessionCommand::UpdateConfig(new_cfg.clone())).await;
        }
        self.reconcile_queue().await;
        Ok(new_cfg)
    }

    pub async fn preview_torrent(&self, req: AddTorrentRequest) -> Result<TorrentPreview, EngineError> {
        let meta = if let Some(path_str) =
            req.torrent_path.as_deref().map(str::trim).filter(|s| !s.is_empty())
        {
            let bytes = tokio::fs::read(path_str).await?;
            TorrentMeta::from_torrent_bytes(&bytes)?
        } else if let Some(b64) = req
            .torrent_base64
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let bytes = decode_base64_standard(b64)
                .ok_or_else(|| EngineError::InvalidRequest("invalid base64 torrent data".into()))?;
            TorrentMeta::from_torrent_bytes(&bytes)?
        } else {
            return Err(EngineError::InvalidRequest(
                "preview requires torrent_path or torrent_base64".into(),
            ));
        };

        Ok(TorrentPreview {
            name: meta.name.clone(),
            info_hash: meta.info_hash_hex(),
            total_bytes: meta.total_length,
            files: meta
                .files
                .iter()
                .enumerate()
                .map(|(index, f)| PreviewFileEntry {
                    index,
                    path: f.display_path.clone(),
                    length: f.length,
                })
                .collect(),
        })
    }

    pub async fn add_torrent(&self, req: AddTorrentRequest) -> Result<TorrentSummary, EngineError> {
        let cfg = self.inner.config.read().await.clone();
        let cat_name = req.category.as_deref().map(str::trim).unwrap_or("");
        let cat_dir = if !cat_name.is_empty() {
            self.inner
                .categories
                .read()
                .await
                .iter()
                .find(|c| c.name == cat_name && !c.download_dir.trim().is_empty())
                .map(|c| PathBuf::from(c.download_dir.trim()))
        } else {
            None
        };
        let final_dir = req
            .download_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or(cat_dir)
            .unwrap_or_else(|| PathBuf::from(&cfg.download_dir));
        tokio::fs::create_dir_all(&final_dir).await?;

        let (bound_ip, ks) = evaluate_interface_binding(&cfg.bind_interface);
        let (meta_opt, magnet_opt, info_hash, raw_torrent_bytes, mag_str) = if let Some(path_str) =
            req.torrent_path.as_deref().map(str::trim).filter(|s| !s.is_empty())
        {
            let bytes = if path_str.starts_with("http://") || path_str.starts_with("https://") {
                let client =
                    build_http_client(path_str, bound_ip, ks, Duration::from_secs(15))?;
                let resp = client
                    .get(path_str)
                    .send()
                    .await
                    .map_err(|e| EngineError::InvalidRequest(e.to_string()))?
                    .error_for_status()
                    .map_err(|e| EngineError::InvalidRequest(e.to_string()))?;
                if resp
                    .content_length()
                    .is_some_and(|len| len > 16 * 1024 * 1024)
                {
                    return Err(EngineError::InvalidRequest(
                        "Plik .torrent przekracza limit 16 MB".into(),
                    ));
                }
                let raw = resp
                    .bytes()
                    .await
                    .map_err(|e| EngineError::InvalidRequest(e.to_string()))?;
                if raw.len() > 16 * 1024 * 1024 {
                    return Err(EngineError::InvalidRequest(
                        "Plik .torrent przekracza limit 16 MB".into(),
                    ));
                }
                raw.to_vec()
            } else {
                tokio::fs::read(path_str).await?
            };
            let meta = TorrentMeta::from_torrent_bytes(&bytes)?;
            let ih = meta.info_hash;
            (Some(Arc::new(meta)), None, ih, Some(bytes), String::new())
        } else if let Some(b64) = req
            .torrent_base64
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let bytes = decode_base64_standard(b64)
                .ok_or_else(|| EngineError::InvalidRequest("invalid base64 torrent data".into()))?;
            let meta = TorrentMeta::from_torrent_bytes(&bytes)?;
            let ih = meta.info_hash;
            (Some(Arc::new(meta)), None, ih, Some(bytes), String::new())
        } else if let Some(uri) = req
            .magnet_uri
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let mag = MagnetUri::parse(uri)?;
            let ih = mag.info_hash;
            (None, Some(mag), ih, None, uri.to_string())
        } else {
            return Err(EngineError::InvalidRequest(
                "provide torrent_path, torrent_base64, or magnet_uri".into(),
            ));
        };

        if self.inner.sessions.read().await.contains_key(&info_hash) {
            return Err(EngineError::AlreadyExists(hex::encode(info_hash)));
        }

        let ih_hex = hex::encode(info_hash);
        let has_torrent_file = if let Some(ref bytes) = raw_torrent_bytes {
            let cache_path = self.inner.torrents_dir.join(format!("{ih_hex}.torrent"));
            tokio::fs::write(cache_path, bytes).await.is_ok()
        } else {
            false
        };

        let inc_trimmed = cfg.incomplete_dir.trim();
        let (target_dir, pending_final_dir) = if !inc_trimmed.is_empty() {
            let inc_path = PathBuf::from(inc_trimmed);
            let already_in_final = meta_opt
                .as_ref()
                .map(|m| final_dir.join(&m.name).exists())
                .unwrap_or(false);
            if inc_path != final_dir && !already_in_final {
                tokio::fs::create_dir_all(&inc_path).await?;
                (inc_path, final_dir.to_string_lossy().into_owned())
            } else {
                (final_dir.clone(), String::new())
            }
        } else {
            (final_dir.clone(), String::new())
        };

        let should_queue_now = cfg.max_active_downloads > 0
            && self.active_download_count().await >= cfg.max_active_downloads;

        let ip_filter = self.inner.ip_filter.read().await.clone();
        let cat = req.category.clone().unwrap_or_default();
        let tgs = req.tags.clone().unwrap_or_default();
        let max_dl = req.max_download_kbps.unwrap_or(0);
        let max_ul = req.max_upload_kbps.unwrap_or(0);
        let ratio_lim = req.ratio_limit.filter(|&r| r > 0.0);
        let seed_time_lim = req.seeding_time_limit_mins.filter(|&m| m > 0);
        let super_seed = req.super_seeding.unwrap_or(false);

        let handle = spawn_torrent_session(SessionSpawnArgs {
            meta: meta_opt,
            magnet: magnet_opt,
            download_dir: target_dir.clone(),
            peer_id: self.inner.peer_id,
            config: cfg.clone(),
            selected_files: req.selected_files.clone(),
            file_priorities: req.file_priorities.clone(),
            sequential: req.sequential,
            initial_paused: false,
            initial_queued: should_queue_now,
            max_download_kbps: max_dl,
            max_upload_kbps: max_ul,
            ratio_limit: ratio_lim,
            seeding_time_limit_mins: seed_time_lim,
            seeded_seconds: 0,
            super_seeding: super_seed,
            category: cat.clone(),
            tags: tgs.clone(),
            torrents_cache_dir: Some(self.inner.torrents_dir.clone()),
            tracker_client: self.inner.tracker_client.clone(),
            dht: Arc::clone(&self.inner.dht),
            lpd: Arc::clone(&self.inner.lpd),
            utp: Arc::clone(&self.inner.utp),
            webseed_client: self.inner.webseed_client.clone(),
            limiter: Arc::clone(&self.inner.limiter),
            ip_filter,
            banned_ips: Arc::clone(&self.inner.banned_ips),
            initial_bound_ip: bound_ip,
            initial_killswitch: ks,
        })
        .await?;

        if cfg.enable_lpd && !ks && !should_queue_now {
            if let Some(ref lpd) = read_std_opt(&self.inner.lpd) {
                lpd.announce_torrent(info_hash, self.listen_port()).await;
            }
        }

        let summary = handle.summary();
        crate::logs::push_log("INFO", "engine", format!("Dodano torrent: „{}”", summary.name));
        self.inner.sessions.write().await.insert(info_hash, handle);
        self.inner.order.write().await.push(info_hash);
        self.inner.persisted.write().await.push(PersistedSession {
            info_hash_hex: ih_hex,
            magnet_uri: mag_str,
            has_torrent_file,
            download_dir: target_dir.to_string_lossy().into_owned(),
            selected_files: req.selected_files,
            file_priorities: req.file_priorities,
            sequential: req.sequential,
            paused: false,
            added_at_unix: summary.added_at_unix,
            max_download_kbps: max_dl,
            max_upload_kbps: max_ul,
            ratio_limit: ratio_lim,
            seeding_time_limit_mins: seed_time_lim,
            seeded_seconds: 0,
            super_seeding: super_seed,
            category: cat,
            tags: tgs,
            final_download_dir: pending_final_dir,
        });
        self.save_persisted_sessions().await;
        self.reconcile_queue().await;
        Ok(summary)
    }

    pub async fn add_torrent_bytes(
        &self,
        torrent_bytes: &[u8],
        download_dir: PathBuf,
    ) -> Result<TorrentHandle, EngineError> {
        let meta = Arc::new(TorrentMeta::from_torrent_bytes(torrent_bytes)?);
        let info_hash = meta.info_hash;
        if self.inner.sessions.read().await.contains_key(&info_hash) {
            return Err(EngineError::AlreadyExists(hex::encode(info_hash)));
        }
        let ih_hex = hex::encode(info_hash);
        let has_torrent_file = tokio::fs::write(
            self.inner.torrents_dir.join(format!("{ih_hex}.torrent")),
            torrent_bytes,
        )
        .await
        .is_ok();

        let cfg = self.inner.config.read().await.clone();
        let ip_filter = self.inner.ip_filter.read().await.clone();
        let (bound_ip, ks) = evaluate_interface_binding(&cfg.bind_interface);
        let handle = spawn_torrent_session(SessionSpawnArgs {
            meta: Some(meta),
            magnet: None,
            download_dir: download_dir.clone(),
            peer_id: self.inner.peer_id,
            config: cfg,
            selected_files: None,
            file_priorities: None,
            sequential: false,
            initial_paused: false,
            initial_queued: false,
            max_download_kbps: 0,
            max_upload_kbps: 0,
            ratio_limit: None,
            seeding_time_limit_mins: None,
            seeded_seconds: 0,
            super_seeding: false,
            category: String::new(),
            tags: Vec::new(),
            torrents_cache_dir: Some(self.inner.torrents_dir.clone()),
            tracker_client: self.inner.tracker_client.clone(),
            dht: Arc::clone(&self.inner.dht),
            lpd: Arc::clone(&self.inner.lpd),
            utp: Arc::clone(&self.inner.utp),
            webseed_client: self.inner.webseed_client.clone(),
            limiter: Arc::clone(&self.inner.limiter),
            ip_filter,
            banned_ips: Arc::clone(&self.inner.banned_ips),
            initial_bound_ip: bound_ip,
            initial_killswitch: ks,
        })
        .await?;

        self.inner
            .sessions
            .write()
            .await
            .insert(info_hash, handle.clone());
        self.inner.order.write().await.push(info_hash);
        self.inner.persisted.write().await.push(PersistedSession {
            info_hash_hex: ih_hex,
            magnet_uri: String::new(),
            has_torrent_file,
            download_dir: download_dir.to_string_lossy().into_owned(),
            selected_files: None,
            file_priorities: None,
            sequential: false,
            paused: false,
            added_at_unix: handle.summary().added_at_unix,
            max_download_kbps: 0,
            max_upload_kbps: 0,
            ratio_limit: None,
            seeding_time_limit_mins: None,
            seeded_seconds: 0,
            super_seeding: false,
            category: String::new(),
            tags: Vec::new(),
            final_download_dir: String::new(),
        });
        self.save_persisted_sessions().await;
        Ok(handle)
    }

    pub async fn create_torrent(
        &self,
        req: CreateTorrentRequest,
    ) -> Result<CreateTorrentResponse, EngineError> {
        let src = PathBuf::from(req.source_path.trim());
        let out = PathBuf::from(req.output_path.trim());
        let spec = CreateTorrentSpec {
            source_path: src.clone(),
            piece_length: req.piece_length,
            format: req.format,
            trackers: req.trackers.clone(),
            web_seeds: req.web_seeds.clone(),
            is_private: req.is_private,
            comment: req.comment.clone(),
        };

        let (encoded, meta) = tokio::task::spawn_blocking(move || create_torrent_from_path(&spec))
            .await
            .map_err(|e| EngineError::InvalidRequest(e.to_string()))??;

        if let Some(parent) = out.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        tokio::fs::write(&out, &encoded).await?;

        let started = if req.start_seeding {
            let seed_parent = if src.is_file() || src.is_dir() {
                src.parent()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("."))
            } else {
                PathBuf::from(".")
            };
            match self.add_torrent_bytes(&encoded, seed_parent).await {
                Ok(h) => Some(h.summary()),
                Err(_) => None,
            }
        } else {
            None
        };

        crate::logs::push_log(
            "INFO",
            "creator",
            format!("Utworzono plik .torrent: {} ({})", out.display(), meta.info_hash_hex()),
        );

        Ok(CreateTorrentResponse {
            output_path: out.to_string_lossy().into_owned(),
            info_hash: meta.info_hash_hex(),
            name: meta.name.clone(),
            piece_count: meta.num_pieces(),
            piece_length: meta.piece_length,
            total_bytes: meta.total_length,
            torrent: started,
        })
    }

    pub async fn update_torrent_options(
        &self,
        id_hex: &str,
        opts: UpdateTorrentOptions,
    ) -> Result<TorrentSummary, EngineError> {
        let handle = self.find_handle(id_hex).await?;
        let norm_hex = hex::encode(handle.info_hash);
        {
            let mut guard = self.inner.persisted.write().await;
            if let Some(p) = guard.iter_mut().find(|x| x.info_hash_hex == norm_hex) {
                if let Some(seq) = opts.sequential {
                    p.sequential = seq;
                }
                if let Some(ref sel) = opts.selected_files {
                    p.selected_files = Some(sel.clone());
                }
                if let Some(ref prios) = opts.file_priorities {
                    p.file_priorities = Some(prios.clone());
                }
                if let Some(dl_k) = opts.max_download_kbps {
                    p.max_download_kbps = dl_k;
                }
                if let Some(ul_k) = opts.max_upload_kbps {
                    p.max_upload_kbps = ul_k;
                }
                if let Some(r) = opts.ratio_limit {
                    p.ratio_limit = if r > 0.0 { Some(r) } else { None };
                }
                if let Some(m) = opts.seeding_time_limit_mins {
                    p.seeding_time_limit_mins = if m > 0 { Some(m) } else { None };
                }
                if let Some(ss) = opts.super_seeding {
                    p.super_seeding = ss;
                }
                if let Some(ref cat) = opts.category {
                    p.category = cat.clone();
                }
                if let Some(ref tgs) = opts.tags {
                    p.tags = tgs.clone();
                }
            }
        }
        handle.send(SessionCommand::UpdateOptions(opts)).await;
        self.save_persisted_sessions().await;
        tokio::time::sleep(Duration::from_millis(30)).await;
        Ok(handle.summary())
    }

    pub async fn list_torrents(&self) -> Vec<TorrentSummary> {
        let order = self.inner.order.read().await.clone();
        let sessions = self.inner.sessions.read().await;
        order
            .into_iter()
            .enumerate()
            .filter_map(|(idx, ih)| {
                sessions.get(&ih).map(|h| {
                    let mut sum = h.summary();
                    sum.queue_position = idx + 1;
                    sum
                })
            })
            .collect()
    }

    pub async fn get_details(&self, id_hex: &str) -> Result<TorrentDetails, EngineError> {
        let handle = self.find_handle(id_hex).await?;
        let mut details = handle.details();
        let order = self.inner.order.read().await;
        if let Some(pos) = order.iter().position(|x| x == &handle.info_hash) {
            details.summary.queue_position = pos + 1;
        }
        Ok(details)
    }

    async fn active_download_count(&self) -> usize {
        let sessions = self.inner.sessions.read().await;
        sessions
            .values()
            .filter(|h| {
                matches!(
                    h.summary().state,
                    TorrentState::Downloading | TorrentState::FetchingMetadata
                )
            })
            .count()
    }

    pub async fn reconcile_queue(&self) {
        let cfg = self.inner.config.read().await.clone();
        let max_dl = cfg.max_active_downloads;
        let max_ul = cfg.max_active_seeds;
        let order = self.inner.order.read().await.clone();
        let sessions = self.inner.sessions.read().await.clone();
        let persisted = self.inner.persisted.read().await.clone();

        let mut active_dl = 0usize;
        let mut active_ul = 0usize;

        for ih in order {
            let Some(handle) = sessions.get(&ih) else {
                continue;
            };
            let ih_hex = hex::encode(ih);
            let is_user_paused = persisted
                .iter()
                .find(|p| p.info_hash_hex == ih_hex)
                .map(|p| p.paused)
                .unwrap_or(false);
            let sum = handle.summary();
            if is_user_paused
                || matches!(
                    sum.state,
                    TorrentState::Paused | TorrentState::Error | TorrentState::Checking
                )
            {
                continue;
            }

            let is_seed = sum.state == TorrentState::Seeding
                || (sum.total_bytes > 0
                    && sum.downloaded_bytes >= sum.total_bytes
                    && sum.progress >= 0.9999);

            if is_seed {
                if max_ul == 0 || active_ul < max_ul {
                    active_ul += 1;
                    if sum.state == TorrentState::Queued {
                        handle.send(SessionCommand::SetQueued(false)).await;
                    }
                } else if sum.state != TorrentState::Queued {
                    handle.send(SessionCommand::SetQueued(true)).await;
                }
            } else if max_dl == 0 || active_dl < max_dl {
                active_dl += 1;
                if sum.state == TorrentState::Queued {
                    handle.send(SessionCommand::SetQueued(false)).await;
                }
            } else if sum.state != TorrentState::Queued {
                handle.send(SessionCommand::SetQueued(true)).await;
            }
        }
    }

    pub async fn move_in_queue(
        &self,
        id_hex: &str,
        action: &str,
    ) -> Result<Vec<TorrentSummary>, EngineError> {
        let ih = parse_id_hex(id_hex)?;
        let norm_hex = hex::encode(ih);
        let first_queued_idx = if action == "next" {
            let order = self.inner.order.read().await.clone();
            let sessions = self.inner.sessions.read().await;
            order.iter().position(|cand| {
                sessions
                    .get(cand)
                    .map(|h| h.summary().state == TorrentState::Queued)
                    .unwrap_or(false)
            })
        } else {
            None
        };

        {
            let mut order = self.inner.order.write().await;
            let Some(pos) = order.iter().position(|x| x == &ih) else {
                return Err(EngineError::NotFound(id_hex.to_string()));
            };
            let last = order.len().saturating_sub(1);
            match action {
                "up" => {
                    if pos > 0 {
                        order.swap(pos, pos - 1);
                    }
                }
                "down" => {
                    if pos < last {
                        order.swap(pos, pos + 1);
                    }
                }
                "top" => {
                    let elem = order.remove(pos);
                    order.insert(0, elem);
                }
                "bottom" => {
                    let elem = order.remove(pos);
                    order.push(elem);
                }
                "next" => {
                    let target_idx = first_queued_idx.unwrap_or(0).min(last);
                    let elem = order.remove(pos);
                    let adj_idx = if pos < target_idx {
                        target_idx.saturating_sub(1)
                    } else {
                        target_idx
                    };
                    order.insert(adj_idx, elem);
                }
                _ => {
                    return Err(EngineError::InvalidRequest(format!(
                        "nieznana akcja kolejki: {action}"
                    )));
                }
            }

            // Reorder persisted to match `order`
            let mut persisted = self.inner.persisted.write().await;
            let mut new_persisted = Vec::with_capacity(persisted.len());
            for ord_ih in order.iter() {
                let hex_k = hex::encode(ord_ih);
                if let Some(idx) = persisted.iter().position(|p| p.info_hash_hex == hex_k) {
                    let mut p = persisted.remove(idx);
                    if action == "next" && p.info_hash_hex == norm_hex {
                        p.paused = false;
                    }
                    new_persisted.push(p);
                }
            }
            new_persisted.extend(persisted.drain(..));
            *persisted = new_persisted;
        }

        if action == "next" {
            if let Ok(h) = self.find_handle(id_hex).await {
                h.send(SessionCommand::SetQueued(false)).await;
            }
        }
        self.save_persisted_sessions().await;
        self.reconcile_queue().await;
        tokio::time::sleep(Duration::from_millis(25)).await;
        Ok(self.list_torrents().await)
    }

    pub async fn force_recheck(&self, id_hex: &str) -> Result<TorrentSummary, EngineError> {
        let handle = self.find_handle(id_hex).await?;
        handle.send(SessionCommand::ForceRecheck).await;
        tokio::time::sleep(Duration::from_millis(30)).await;
        Ok(handle.summary())
    }

    pub async fn move_torrent_storage(
        &self,
        id_hex: &str,
        new_dir_str: String,
    ) -> Result<TorrentSummary, EngineError> {
        let trimmed = new_dir_str.trim();
        if trimmed.is_empty() {
            return Err(EngineError::InvalidRequest(
                "ścieżka docelowa nie może być pusta".into(),
            ));
        }
        let handle = self.find_handle(id_hex).await?;
        let norm_hex = hex::encode(handle.info_hash);
        let (tx, rx) = oneshot::channel();
        handle
            .send(SessionCommand::MoveStorage {
                new_dir: PathBuf::from(trimmed),
                reply: tx,
            })
            .await;
        let res = rx
            .await
            .map_err(|_| EngineError::InvalidRequest("sesja torrenta została zamknięta".into()))?;
        if let Err(err_msg) = res {
            return Err(EngineError::InvalidRequest(err_msg));
        }
        if let Some(p) = self
            .inner
            .persisted
            .write()
            .await
            .iter_mut()
            .find(|x| x.info_hash_hex == norm_hex)
        {
            p.download_dir = trimmed.to_string();
        }
        self.save_persisted_sessions().await;
        Ok(handle.summary())
    }

    pub async fn bulk_action(&self, req: BulkTorrentRequest) -> Result<usize, EngineError> {
        let mut count = 0usize;
        for id in &req.ids {
            let res = match req.action.as_str() {
                "pause" => self.pause_torrent(id).await.map(|_| ()),
                "resume" => self.resume_torrent(id).await.map(|_| ()),
                "delete" => self.remove_torrent(id, req.delete_files).await,
                "queue_top" => self.move_in_queue(id, "top").await.map(|_| ()),
                "queue_bottom" => self.move_in_queue(id, "bottom").await.map(|_| ()),
                "set_category" => self
                    .update_torrent_options(
                        id,
                        UpdateTorrentOptions {
                            category: req.category.clone(),
                            ..Default::default()
                        },
                    )
                    .await
                    .map(|_| ()),
                "set_tags" => self
                    .update_torrent_options(
                        id,
                        UpdateTorrentOptions {
                            tags: req.tags.clone(),
                            ..Default::default()
                        },
                    )
                    .await
                    .map(|_| ()),
                _ => {
                    return Err(EngineError::InvalidRequest(format!(
                        "nieznana akcja zbiorcza: {}",
                        req.action
                    )));
                }
            };
            if res.is_ok() {
                count += 1;
            }
        }
        Ok(count)
    }

    pub async fn get_categories(&self) -> Vec<CategoryConfig> {
        self.inner.categories.read().await.clone()
    }

    pub async fn update_categories(
        &self,
        cats: Vec<CategoryConfig>,
    ) -> Result<Vec<CategoryConfig>, EngineError> {
        *self.inner.categories.write().await = cats.clone();
        if let Ok(json) = serde_json::to_vec_pretty(&cats) {
            let _ = tokio::fs::write(&self.inner.categories_path, json).await;
        }
        Ok(cats)
    }

    pub async fn rss_state(&self) -> RssState {
        self.inner.rss.get_state().await
    }

    pub async fn add_rss_feed(&self, req: AddRssFeedRequest) -> Result<RssFeed, EngineError> {
        let feed = self.inner.rss.add_feed(req).await?;
        self.refresh_rss().await;
        Ok(feed)
    }

    pub async fn remove_rss_feed(&self, id: &str) {
        self.inner.rss.remove_feed(id).await;
    }

    pub async fn add_rss_rule(&self, req: AddRssRuleRequest) -> Result<RssRule, EngineError> {
        let rule = self.inner.rss.add_rule(req).await?;
        self.refresh_rss().await;
        Ok(rule)
    }

    pub async fn remove_rss_rule(&self, id: &str) {
        self.inner.rss.remove_rule(id).await;
    }

    pub async fn refresh_rss(&self) -> RssState {
        let cfg = self.inner.config.read().await.clone();
        let (bound_ip, ks) = evaluate_interface_binding(&cfg.bind_interface);
        if ks {
            return self.inner.rss.get_state().await;
        }
        let matches = self.inner.rss.poll_once_with_bind(bound_ip).await;
        for (title, feed_name, mut add_req) in matches {
            if add_req.download_dir.is_none() && add_req.category.is_some() {
                let cat_name = add_req.category.as_deref().unwrap_or("");
                if let Some(cat) = self
                    .inner
                    .categories
                    .read()
                    .await
                    .iter()
                    .find(|c| c.name == cat_name && !c.download_dir.trim().is_empty())
                {
                    add_req.download_dir = Some(cat.download_dir.clone());
                }
            }
            if let Ok(summary) = self.add_torrent(add_req).await {
                let ts = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                crate::logs::push_log(
                    "INFO",
                    "rss",
                    format!("RSS ({feed_name}) dopasowano i dodano: „{title}”"),
                );
                self.inner
                    .rss
                    .push_match_notification(RssMatchNotification {
                        id: format!("{ts}_{}", summary.id),
                        title,
                        feed_name,
                        torrent_id: summary.id,
                        timestamp_ms: ts,
                    })
                    .await;
            }
        }
        self.inner.rss.get_state().await
    }

    pub async fn download_rss_item(&self, link: String, category: Option<String>) -> Result<TorrentSummary, EngineError> {
        let trimmed = link.trim().to_string();
        if trimmed.is_empty() {
            return Err(EngineError::InvalidRequest("pusty adres elementu RSS".into()));
        }
        let mut req = AddTorrentRequest {
            category: category.clone(),
            ..Default::default()
        };
        if let Some(cat_name) = category.as_deref().filter(|s| !s.is_empty()) {
            if let Some(cat) = self
                .inner
                .categories
                .read()
                .await
                .iter()
                .find(|c| c.name == cat_name && !c.download_dir.trim().is_empty())
            {
                req.download_dir = Some(cat.download_dir.clone());
            }
        }
        if trimmed.to_ascii_lowercase().starts_with("magnet:?") {
            req.magnet_uri = Some(trimmed.clone());
        } else {
            req.torrent_path = Some(trimmed.clone());
        }
        let res = self.add_torrent(req).await?;
        self.inner.rss.mark_downloaded_target(&trimmed).await;
        Ok(res)
    }

    pub async fn port_check(&self, req: PortCheckRequest) -> PortCheckResponse {
        let cfg = self.inner.config.read().await.clone();
        let port = self.listen_port();
        let nat_status = self.inner.nat.status_text().await;
        let (bound_ip, ks) = evaluate_interface_binding(&cfg.bind_interface);
        let probe_ip = bound_ip.unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
        let local_bound = if ks || port == 0 {
            false
        } else {
            tokio::net::TcpStream::connect(SocketAddr::new(probe_ip, port))
                .await
                .is_ok()
        };

        let mut externally_reachable = None;
        let mut external_ip = None;
        if !ks {
            if let Some(probe_url) = req
                .external_probe_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let target_url = if probe_url.contains("{port}") {
                    probe_url.replace("{port}", &port.to_string())
                } else if probe_url.contains('?') {
                    format!("{probe_url}&port={port}")
                } else {
                    format!("{probe_url}?port={port}")
                };
                if let Ok(client) =
                    build_http_client(&target_url, bound_ip, ks, Duration::from_secs(6))
                {
                    if let Ok(resp) = client.get(&target_url).send().await {
                        if let Ok(bytes) = resp.bytes().await {
                            if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                                externally_reachable = val
                                    .get("open")
                                    .and_then(|v| v.as_bool())
                                    .or_else(|| val.get("reachable").and_then(|v| v.as_bool()));
                                external_ip = val
                                    .get("ip")
                                    .and_then(|v| v.as_str())
                                    .map(str::to_string);
                            }
                        }
                    }
                }
            } else if let Ok(client) = build_http_client(
                "https://api.ipify.org?format=json",
                bound_ip,
                ks,
                Duration::from_secs(4),
            ) {
                if let Ok(resp) = client.get("https://api.ipify.org?format=json").send().await {
                    if let Ok(bytes) = resp.bytes().await {
                        if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                            external_ip = val
                                .get("ip")
                                .and_then(|v| v.as_str())
                                .map(str::to_string);
                        }
                    }
                }
            }
        }

        let message = if ks {
            format!(
                "Blokada VPN aktywna – interfejs „{}” nie jest podłączony.",
                cfg.bind_interface
            )
        } else if let Some(true) = externally_reachable {
            format!("Port {port} jest otwarty i osiągalny z internetu.")
        } else if let Some(false) = externally_reachable {
            format!(
                "Port {port} działa lokalnie, ale z zewnątrz jest zamknięty (sprawdź router/firewall)."
            )
        } else if local_bound {
            format!(
                "Port {port} nasłuchuje lokalnie (NAT: {}). Aby sprawdzić otwarcie z internetu, podaj URL testu lub włącz UPnP w routerze.",
                if nat_status.is_empty() { "brak mapowania" } else { &nat_status }
            )
        } else {
            format!("Port {port} nie odpowiada lokalnie.")
        };

        PortCheckResponse {
            listen_port: port,
            local_bound,
            nat_status,
            bind_interface: cfg.bind_interface,
            killswitch_active: ks,
            externally_reachable,
            external_ip,
            message,
        }
    }

    pub async fn check_update(&self, req: UpdateCheckRequest) -> Result<UpdateCheckResponse, EngineError> {
        let cfg = self.inner.config.read().await.clone();
        let url = req
            .url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                let c = cfg.update_check_url.trim();
                (!c.is_empty()).then_some(c)
            })
            .unwrap_or("https://api.github.com/repos/Przemo320/turbotorrent/releases/latest")
            .to_string();
        let current_version = req
            .current_version
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "1.0.0".to_string());

        let (bound_ip, ks) = evaluate_interface_binding(&cfg.bind_interface);
        let json_val: serde_json::Value =
            if url.starts_with("http://") || url.starts_with("https://") {
                let client = build_http_client(&url, bound_ip, ks, Duration::from_secs(10))?;
                let bytes = client
                    .get(&url)
                    .header("User-Agent", format!("TurboTorrent/{current_version}"))
                    .header("Accept", "application/vnd.github+json")
                    .send()
                    .await
                    .map_err(|e| EngineError::InvalidRequest(e.to_string()))?
                    .error_for_status()
                    .map_err(|e| EngineError::InvalidRequest(e.to_string()))?
                    .bytes()
                    .await
                    .map_err(|e| EngineError::InvalidRequest(e.to_string()))?;
                serde_json::from_slice(&bytes)
                    .map_err(|e| EngineError::InvalidRequest(e.to_string()))?
            } else {
                let raw = tokio::fs::read_to_string(&url).await?;
                serde_json::from_str(&raw)
                    .map_err(|e| EngineError::InvalidRequest(e.to_string()))?
            };

        let latest_version = json_val
            .get("version")
            .or_else(|| json_val.get("tag_name"))
            .or_else(|| json_val.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or(&current_version)
            .trim()
            .to_string();
        let download_url = json_val
            .get("download_url")
            .or_else(|| json_val.get("html_url"))
            .or_else(|| json_val.get("url"))
            .and_then(|v| v.as_str())
            .unwrap_or("https://github.com/Przemo320/turbotorrent/releases")
            .trim()
            .to_string();
        let release_notes = json_val
            .get("notes")
            .or_else(|| json_val.get("release_notes"))
            .or_else(|| json_val.get("body"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .chars()
            .take(1200)
            .collect::<String>();

        let (asset_name, asset_url, asset_size, sha256_url) = pick_release_assets(&json_val);
        let update_available = is_newer_version(&current_version, &latest_version);

        Ok(UpdateCheckResponse {
            current_version,
            latest_version,
            update_available,
            download_url,
            release_notes,
            checked_url: url,
            asset_name,
            asset_url,
            asset_size,
            sha256_url,
        })
    }

    pub async fn download_update_asset<F>(
        &self,
        info: &UpdateCheckResponse,
        on_progress: F,
    ) -> Result<PathBuf, EngineError>
    where
        F: Fn(u64, u64) + Send + Sync + 'static,
    {
        use tokio::io::AsyncWriteExt;

        let url = info.asset_url.as_deref().ok_or_else(|| {
            EngineError::InvalidRequest(
                "To wydanie nie zawiera paczki TurboTorrent-Portable-*.exe.".into(),
            )
        })?;
        let name = info.asset_name.as_deref().ok_or_else(|| {
            EngineError::InvalidRequest("Brak nazwy pliku aktualizacji.".into())
        })?;
        if !is_allowed_update_download_url(url) {
            return Err(EngineError::InvalidRequest(
                "Niedozwolony adres pobierania aktualizacji.".into(),
            ));
        }

        let cfg = self.inner.config.read().await.clone();
        let (bound_ip, ks) = evaluate_interface_binding(&cfg.bind_interface);
        let client = build_http_client(url, bound_ip, ks, Duration::from_secs(300))?;

        let ver_clean = sanitize_update_version(&info.latest_version);
        let tmp_dir = std::env::temp_dir().join(format!("turbotorrent-update-{ver_clean}"));
        let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
        tokio::fs::create_dir_all(&tmp_dir).await?;
        let dest = tmp_dir.join(name);

        let mut resp = client
            .get(url)
            .header("User-Agent", format!("TurboTorrent/{}", info.current_version))
            .send()
            .await
            .map_err(|e| EngineError::InvalidRequest(e.to_string()))?
            .error_for_status()
            .map_err(|e| EngineError::InvalidRequest(e.to_string()))?;

        let total = resp.content_length().unwrap_or(info.asset_size);
        on_progress(0, total);

        let mut file = tokio::fs::File::create(&dest).await?;
        let mut downloaded = 0u64;
        let mut last_reported = 0u64;
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| EngineError::InvalidRequest(e.to_string()))?
        {
            file.write_all(&chunk).await?;
            downloaded += chunk.len() as u64;
            if downloaded - last_reported >= 64 * 1024 || (total > 0 && downloaded >= total) {
                on_progress(downloaded, total);
                last_reported = downloaded;
            }
        }
        file.flush().await?;
        drop(file);

        if downloaded == 0 {
            let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
            return Err(EngineError::InvalidRequest(
                "Pobrany plik aktualizacji jest pusty.".into(),
            ));
        }
        if info.asset_size > 0 && downloaded != info.asset_size {
            let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
            return Err(EngineError::InvalidRequest(format!(
                "Rozmiar pobranego pliku nie zgadza się ({downloaded} B zamiast {} B).",
                info.asset_size
            )));
        }
        on_progress(downloaded, downloaded.max(total));
        Ok(dest)
    }

    pub async fn verify_update_sha256(
        &self,
        info: &UpdateCheckResponse,
        portable_exe: &std::path::Path,
    ) -> Result<(), EngineError> {
        verify_pe_magic(portable_exe).map_err(EngineError::InvalidRequest)?;

        let (Some(sha_url), Some(name)) = (info.sha256_url.as_deref(), info.asset_name.as_deref())
        else {
            return Ok(());
        };
        if !is_allowed_update_download_url(sha_url) {
            return Ok(());
        }

        let cfg = self.inner.config.read().await.clone();
        let (bound_ip, ks) = evaluate_interface_binding(&cfg.bind_interface);
        let client = build_http_client(sha_url, bound_ip, ks, Duration::from_secs(15))?;
        let text = match client
            .get(sha_url)
            .header("User-Agent", format!("TurboTorrent/{}", info.current_version))
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r.text().await.unwrap_or_default(),
            _ => return Ok(()),
        };

        if let Some(expected) = parse_sha256_sum(&text, name) {
            let path = portable_exe.to_path_buf();
            let actual = tokio::task::spawn_blocking(move || compute_file_sha256(&path))
                .await
                .map_err(|e| EngineError::InvalidRequest(e.to_string()))?
                .map_err(EngineError::InvalidRequest)?;
            if actual != expected {
                return Err(EngineError::InvalidRequest(
                    "Suma kontrolna SHA-256 pobranego pliku nie zgadza się — przerwano aktualizację."
                        .into(),
                ));
            }
        }
        Ok(())
    }

    pub async fn get_search_providers(&self) -> Vec<SearchProvider> {
        self.inner.search.get_providers().await
    }

    pub async fn update_search_providers(
        &self,
        list: Vec<SearchProvider>,
    ) -> Vec<SearchProvider> {
        self.inner.search.update_providers(list).await
    }

    pub async fn test_search_provider(&self, provider: SearchProvider) -> TestProviderResponse {
        let cfg = self.inner.config.read().await.clone();
        let (bound_ip, ks) = evaluate_interface_binding(&cfg.bind_interface);
        if ks && !is_loopback_url(&provider.url) {
            return TestProviderResponse {
                ok: false,
                message: "Blokada VPN aktywna — interfejs sieciowy odłączony".to_string(),
                latency_ms: 0,
            };
        }
        self.inner
            .search
            .test_provider_with_bind(&provider, bound_ip)
            .await
    }

    pub async fn search_torrents(&self, req: SearchQueryRequest) -> SearchResponse {
        let cfg = self.inner.config.read().await.clone();
        let (bound_ip, ks) = evaluate_interface_binding(&cfg.bind_interface);
        if ks {
            let has_non_loopback = self
                .inner
                .search
                .get_providers()
                .await
                .into_iter()
                .any(|p| p.enabled && !is_loopback_url(&p.url));
            if has_non_loopback {
                return SearchResponse {
                    query: req.query.trim().to_string(),
                    results: Vec::new(),
                    errors: vec![SearchProviderError {
                        provider_id: "killswitch".to_string(),
                        provider_name: "Kill-Switch VPN".to_string(),
                        error: "Blokada VPN aktywna — ruch zewnętrzny wstrzymany".to_string(),
                    }],
                    elapsed_ms: 0,
                };
            }
        }
        self.inner.search.search_with_bind(req, bound_ip).await
    }

    pub async fn detect_local_indexers(&self) -> Vec<DetectedIndexer> {
        self.inner.search.detect_local_indexers().await
    }

    pub async fn import_search_providers(
        &self,
        req: ImportProvidersRequest,
    ) -> Result<ImportProvidersResponse, EngineError> {
        let json_str = if !req.json_text.trim().is_empty() {
            req.json_text
        } else if !req.path.trim().is_empty() {
            tokio::fs::read_to_string(req.path.trim()).await?
        } else {
            return Err(EngineError::InvalidRequest(
                "podaj ścieżkę pliku JSON lub treść źródeł".into(),
            ));
        };
        let (imported, providers) = self
            .inner
            .search
            .import_providers_from_json(&json_str)
            .await
            .map_err(EngineError::InvalidRequest)?;
        Ok(ImportProvidersResponse {
            imported,
            providers,
        })
    }

    pub async fn export_search_providers(&self, path_str: &str) -> Result<usize, EngineError> {
        let p = PathBuf::from(path_str.trim());
        self.inner
            .search
            .export_providers_to_path(&p)
            .await
            .map_err(EngineError::InvalidRequest)
    }

    pub async fn process_incomplete_moves(&self) -> usize {
        let candidates: Vec<(String, String)> = {
            let persisted = self.inner.persisted.read().await;
            persisted
                .iter()
                .filter(|p| !p.final_download_dir.trim().is_empty() && p.final_download_dir != p.download_dir)
                .map(|p| (p.info_hash_hex.clone(), p.final_download_dir.clone()))
                .collect()
        };
        let mut moved = 0usize;
        for (ih_hex, final_dir) in candidates {
            let Ok(handle) = self.find_handle(&ih_hex).await else {
                continue;
            };
            if handle.summary().state != TorrentState::Seeding {
                continue;
            }
            if self.move_torrent_storage(&ih_hex, final_dir).await.is_ok() {
                if let Some(p) = self
                    .inner
                    .persisted
                    .write()
                    .await
                    .iter_mut()
                    .find(|x| x.info_hash_hex == ih_hex)
                {
                    p.final_download_dir.clear();
                }
                self.save_persisted_sessions().await;
                moved += 1;
            }
        }
        moved
    }

    pub async fn execute_power_action(&self, action: &str) -> Result<(), EngineError> {
        match action.trim().to_ascii_lowercase().as_str() {
            "sleep" => {
                crate::logs::push_log("INFO", "system", "Wykonywanie uśpienia systemu po zakończeniu pobierań.");
                #[cfg(target_os = "windows")]
                {
                    let _ = std::process::Command::new("rundll32.exe")
                        .args(["powrprof.dll,SetSuspendState", "0,1,0"])
                        .spawn();
                }
                Ok(())
            }
            "shutdown" => {
                crate::logs::push_log("INFO", "system", "Wykonywanie wyłączenia systemu po zakończeniu pobierań.");
                #[cfg(target_os = "windows")]
                {
                    let _ = std::process::Command::new("shutdown")
                        .args(["/s", "/t", "5"])
                        .spawn();
                }
                Ok(())
            }
            other => Err(EngineError::InvalidRequest(format!(
                "nieznana akcja zasilania: {other}"
            ))),
        }
    }

    pub async fn pause_torrent(&self, id_hex: &str) -> Result<TorrentSummary, EngineError> {
        let handle = self.find_handle(id_hex).await?;
        let norm_hex = hex::encode(handle.info_hash);
        if let Some(p) = self
            .inner
            .persisted
            .write()
            .await
            .iter_mut()
            .find(|x| x.info_hash_hex == norm_hex)
        {
            p.paused = true;
        }
        handle.send(SessionCommand::Pause).await;
        self.save_persisted_sessions().await;
        tokio::time::sleep(Duration::from_millis(30)).await;
        self.reconcile_queue().await;
        Ok(handle.summary())
    }

    pub async fn resume_torrent(&self, id_hex: &str) -> Result<TorrentSummary, EngineError> {
        let handle = self.find_handle(id_hex).await?;
        let norm_hex = hex::encode(handle.info_hash);
        if let Some(p) = self
            .inner
            .persisted
            .write()
            .await
            .iter_mut()
            .find(|x| x.info_hash_hex == norm_hex)
        {
            p.paused = false;
        }
        handle.send(SessionCommand::Resume).await;
        self.save_persisted_sessions().await;
        tokio::time::sleep(Duration::from_millis(30)).await;
        self.reconcile_queue().await;
        Ok(handle.summary())
    }

    pub async fn pause_all(&self) {
        for p in self.inner.persisted.write().await.iter_mut() {
            p.paused = true;
        }
        let handles: Vec<TorrentHandle> =
            self.inner.sessions.read().await.values().cloned().collect();
        for h in handles {
            h.send(SessionCommand::Pause).await;
        }
        self.save_persisted_sessions().await;
    }

    pub async fn resume_all(&self) {
        for p in self.inner.persisted.write().await.iter_mut() {
            p.paused = false;
        }
        let handles: Vec<TorrentHandle> =
            self.inner.sessions.read().await.values().cloned().collect();
        for h in handles {
            h.send(SessionCommand::Resume).await;
        }
        self.save_persisted_sessions().await;
        self.reconcile_queue().await;
    }

    pub async fn remove_torrent(
        &self,
        id_hex: &str,
        delete_files: bool,
    ) -> Result<(), EngineError> {
        let ih = parse_id_hex(id_hex)?;
        let norm_hex = hex::encode(ih);
        let removed = self.inner.sessions.write().await.remove(&ih);
        self.inner.order.write().await.retain(|x| x != &ih);
        self.inner
            .persisted
            .write()
            .await
            .retain(|x| x.info_hash_hex != norm_hex);
        let _ = tokio::fs::remove_file(self.inner.torrents_dir.join(format!("{norm_hex}.torrent"))).await;
        let _ = tokio::fs::remove_file(self.inner.torrents_dir.join(format!("{norm_hex}.info"))).await;
        self.save_persisted_sessions().await;
        if let Some(handle) = removed {
            handle.send(SessionCommand::Stop { delete_files }).await;
            self.reconcile_queue().await;
            Ok(())
        } else {
            Err(EngineError::NotFound(id_hex.to_string()))
        }
    }

    pub async fn reannounce_torrent(&self, id_hex: &str) -> Result<(), EngineError> {
        let handle = self.find_handle(id_hex).await?;
        handle.send(SessionCommand::Reannounce).await;
        Ok(())
    }

    pub async fn add_tracker(&self, id_hex: &str, url: String) -> Result<(), EngineError> {
        let trimmed = url.trim().to_string();
        if !trimmed.starts_with("http://")
            && !trimmed.starts_with("https://")
            && !trimmed.starts_with("udp://")
        {
            return Err(EngineError::InvalidRequest(
                "tracker URL must start with udp://, http://, or https://".into(),
            ));
        }
        let handle = self.find_handle(id_hex).await?;
        handle.send(SessionCommand::AddTracker(trimmed)).await;
        Ok(())
    }

    pub async fn inject_peers(&self, id_hex: &str, peers: Vec<SocketAddr>) -> Result<(), EngineError> {
        let handle = self.find_handle(id_hex).await?;
        handle
            .send(SessionCommand::InjectPeers {
                peers,
                source: "direct".into(),
            })
            .await;
        Ok(())
    }

    pub async fn build_ws_snapshot(&self) -> WsSnapshot {
        let torrents = self.list_torrents().await;
        let global_download_bps: u64 = torrents.iter().map(|t| t.download_bps).sum();
        let global_upload_bps: u64 = torrents.iter().map(|t| t.upload_bps).sum();
        let global_peak_download_bps: u64 = torrents.iter().map(|t| t.peak_download_bps).sum();
        let total_in_flight: usize = torrents.iter().map(|t| t.in_flight_requests).sum();
        let total_disk_queue: usize = torrents.iter().map(|t| t.disk_queue_depth).sum();
        let queued_count = torrents
            .iter()
            .filter(|t| t.state == TorrentState::Queued)
            .count();
        let dht_nodes = if let Some(ref d) = read_std_opt(&self.inner.dht) {
            d.routing_size().await
        } else {
            0
        };
        let nat_status = self.inner.nat.status_text().await;
        let blocked_ips_count = self.inner.ip_filter.read().await.rule_count();
        let banned_peers_count = self
            .inner
            .banned_ips
            .read()
            .map(|b| b.len())
            .unwrap_or(0);
        let killswitch_active = self
            .inner
            .killswitch_active
            .load(AtomicOrdering::Relaxed);
        let bound_interface_ip = self
            .inner
            .bound_ip_cache
            .read()
            .ok()
            .and_then(|g| g.map(|ip| ip.to_string()));
        let recent_rss_matches = self.inner.rss.recent_notifications().await;
        let timestamp_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);

        WsSnapshot {
            timestamp_ms,
            global_download_bps,
            global_upload_bps,
            global_peak_download_bps,
            total_in_flight,
            total_disk_queue,
            dht_nodes,
            listen_port: self.listen_port(),
            nat_status,
            blocked_ips_count,
            killswitch_active,
            bound_interface_ip,
            queued_count,
            banned_peers_count,
            recent_rss_matches,
            torrents,
        }
    }

    pub async fn shutdown(&self) {
        if let Some(stop) = self.inner.net_stop.lock().await.take() {
            stop.notify_waiters();
        }
        self.inner.nat.unmap_ports().await;
        if let Some(ref utp) = read_std_opt(&self.inner.utp) {
            utp.shutdown();
        }
        if let Some(ref lpd) = read_std_opt(&self.inner.lpd) {
            lpd.shutdown();
        }
        if let Some(ref d) = read_std_opt(&self.inner.dht) {
            let _ = d.save_state(&self.inner.dht_state_path).await;
            d.shutdown();
        }
        self.inner.rss.save().await;
        let handles: Vec<TorrentHandle> = self
            .inner
            .sessions
            .write()
            .await
            .drain()
            .map(|(_, h)| h)
            .collect();
        for h in handles {
            h.send(SessionCommand::Stop {
                delete_files: false,
            })
            .await;
        }
        tokio::time::sleep(Duration::from_millis(80)).await;
    }

    async fn find_handle(&self, id_hex: &str) -> Result<TorrentHandle, EngineError> {
        let ih = parse_id_hex(id_hex)?;
        self.inner
            .sessions
            .read()
            .await
            .get(&ih)
            .cloned()
            .ok_or_else(|| EngineError::NotFound(id_hex.to_string()))
    }

    fn spawn_inbound_accept_loop(&self, listener: TcpListener, stop: Arc<Notify>) {
        let inner = Arc::clone(&self.inner);
        tokio::spawn(async move {
            loop {
                let accept_res = tokio::select! {
                    _ = stop.notified() => break,
                    res = listener.accept() => res,
                };
                let Ok((stream, addr)) = accept_res else {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                    continue;
                };
                let _ = stream.set_nodelay(true);
                let inner_conn = Arc::clone(&inner);
                tokio::spawn(async move {
                    if inner_conn
                        .killswitch_active
                        .load(std::sync::atomic::Ordering::Relaxed)
                    {
                        return;
                    }
                    let cfg = inner_conn.config.read().await.clone();
                    let is_banned = inner_conn
                        .banned_ips
                        .read()
                        .map(|b| b.contains(&addr.ip()))
                        .unwrap_or(false);
                    if is_banned
                        || (cfg.enable_ip_filter
                            && inner_conn.ip_filter.read().await.is_blocked(addr.ip()))
                    {
                        return;
                    }

                    let known_hashes: Vec<[u8; 20]> =
                        inner_conn.sessions.read().await.keys().copied().collect();

                    let Ok(Ok((mut peer_stream, mse_hash))) =
                        timeout(Duration::from_secs(5), accept_plain_or_mse(stream, &known_hashes))
                            .await
                    else {
                        return;
                    };

                    // Enforce "Encrypted connections only" on inbound streams
                    if cfg.require_encryption && mse_hash.is_none() {
                        return;
                    }

                    let mut hs_buf = [0u8; HANDSHAKE_LEN];
                    let Ok(Ok(_)) =
                        timeout(Duration::from_secs(5), peer_stream.read_exact(&mut hs_buf)).await
                    else {
                        return;
                    };
                    let Ok(remote_hs) = Handshake::from_bytes(&hs_buf) else {
                        return;
                    };
                    if remote_hs.peer_id == inner_conn.peer_id {
                        return;
                    }
                    let maybe_handle = inner_conn
                        .sessions
                        .read()
                        .await
                        .get(&remote_hs.info_hash)
                        .cloned();
                    if let Some(handle) = maybe_handle {
                        let src = match peer_stream {
                            tt_proto::PeerStream::Mse { .. } => "incoming (MSE)".to_string(),
                            _ => "incoming".to_string(),
                        };
                        handle
                            .send(SessionCommand::AddIncomingPeer {
                                stream: Box::new(peer_stream),
                                addr,
                                remote_hs,
                                source: src,
                            })
                            .await;
                    }
                });
            }
        });
    }

    fn spawn_telemetry_broadcaster(&self) {
        let engine = self.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(500));
            let mut peak_global = 0u64;
            let mut ticks: u64 = 0;
            loop {
                interval.tick().await;
                ticks = ticks.wrapping_add(1);
                {
                    let cfg = engine.inner.config.read().await;
                    let (dl, ul) = effective_limits(&cfg);
                    engine.inner.limiter.update_limits(dl, ul);
                }
                engine.inner.limiter.reset_half_second_budget();
                if ticks.is_multiple_of(2) {
                    engine.reconcile_queue().await;
                }
                let mut snap = engine.build_ws_snapshot().await;
                if snap.global_download_bps > peak_global {
                    peak_global = snap.global_download_bps;
                }
                snap.global_peak_download_bps = peak_global;
                let _ = engine.inner.ws_tx.send(snap);
            }
        });
    }

    fn spawn_background_maintenance(&self) {
        let engine = self.clone();
        tokio::spawn(async move {
            let mut tick_1s = tokio::time::interval(Duration::from_secs(1));
            let mut tick_rss = tokio::time::interval(Duration::from_secs(300));
            tick_rss.tick().await;
            loop {
                tokio::select! {
                    _ = tick_1s.tick() => {
                        engine.process_incomplete_moves().await;
                        let cfg = engine.inner.config.read().await.clone();
                        let (bound_ip, ks) = evaluate_interface_binding(&cfg.bind_interface);
                        let prev_ks = engine
                            .inner
                            .killswitch_active
                            .swap(ks, std::sync::atomic::Ordering::Relaxed);
                        let prev_ip = engine
                            .inner
                            .bound_ip_cache
                            .read()
                            .ok()
                            .and_then(|g| *g);
                        if prev_ks != ks || prev_ip != bound_ip {
                            if let Ok(mut g) = engine.inner.bound_ip_cache.write() {
                                *g = bound_ip;
                            }
                            if let Err(e) = engine
                                .bind_network_listeners(&cfg, bound_ip, ks, true)
                                .await
                            {
                                crate::logs::push_log(
                                    "WARN",
                                    "vpn",
                                    format!("Nie udało się przebindować gniazd po zmianie interfejsu: {e}"),
                                );
                            }
                            if ks && !prev_ks {
                                crate::logs::push_log(
                                    "WARN",
                                    "vpn",
                                    format!("Aktywowano blokadę ruchu (Kill-Switch): interfejs „{}” rozłączony", cfg.bind_interface),
                                );
                            } else if !ks && prev_ks {
                                crate::logs::push_log(
                                    "INFO",
                                    "vpn",
                                    format!("Interfejs „{}” przywrócony — odblokowano ruch", cfg.bind_interface),
                                );
                            }
                            let handles: Vec<TorrentHandle> =
                                engine.inner.sessions.read().await.values().cloned().collect();
                            for h in handles {
                                h.send(SessionCommand::SetKillSwitch {
                                    active: ks,
                                    bound_ip,
                                })
                                .await;
                            }
                        }
                    }
                    _ = tick_rss.tick() => {
                        let has_feeds = !engine.inner.rss.get_state().await.feeds.is_empty();
                        if has_feeds
                            && !engine
                                .inner
                                .killswitch_active
                                .load(std::sync::atomic::Ordering::Relaxed)
                        {
                            engine.refresh_rss().await;
                        }
                    }
                }
            }
        });
    }
}

fn is_newer_version(current: &str, latest: &str) -> bool {
    let parse_ver = |s: &str| -> Vec<u64> {
        s.trim()
            .trim_start_matches(['v', 'V'])
            .split('.')
            .map(|part| {
                part.chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse::<u64>()
                    .unwrap_or(0)
            })
            .collect()
    };
    let mut a = parse_ver(current);
    let mut b = parse_ver(latest);
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    b > a
}

fn effective_limits(cfg: &EngineConfig) -> (u64, u64) {
    if cfg.scheduler_enabled && is_hour_in_window(local_hour_24(), cfg.scheduler_start_hour, cfg.scheduler_end_hour) {
        (cfg.scheduler_dl_kbps, cfg.scheduler_ul_kbps)
    } else {
        (cfg.max_download_kbps, cfg.max_upload_kbps)
    }
}

fn is_hour_in_window(hour: u8, start: u8, end: u8) -> bool {
    if start == end {
        return true;
    }
    if start < end {
        hour >= start && hour < end
    } else {
        hour >= start || hour < end
    }
}

#[cfg(windows)]
fn local_hour_24() -> u8 {
    #[repr(C)]
    struct SystemTimeWin {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    extern "system" {
        fn GetLocalTime(lp_system_time: *mut SystemTimeWin);
    }
    let mut st = SystemTimeWin {
        year: 0,
        month: 0,
        day_of_week: 0,
        day: 0,
        hour: 0,
        minute: 0,
        second: 0,
        milliseconds: 0,
    };
    unsafe {
        GetLocalTime(&mut st);
    }
    st.hour.min(23) as u8
}

#[cfg(not(windows))]
fn local_hour_24() -> u8 {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    ((secs / 3600) % 24) as u8
}

fn parse_id_hex(id_hex: &str) -> Result<[u8; 20], EngineError> {
    let raw = hex::decode(id_hex.trim())
        .map_err(|_| EngineError::InvalidRequest("torrent id must be 40-char hex".into()))?;
    if raw.len() != 20 {
        return Err(EngineError::InvalidRequest(
            "torrent id must be 20 bytes (40 hex chars)".into(),
        ));
    }
    let mut out = [0u8; 20];
    out.copy_from_slice(&raw);
    Ok(out)
}

fn decode_base64_standard(input: &str) -> Option<Vec<u8>> {
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if clean.is_empty() || !clean.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.as_chunks::<4>().0 {
        let mut vals = [0u8; 4];
        let mut pad = 0usize;
        for (i, &c) in chunk.iter().enumerate() {
            if c == b'=' {
                pad += 1;
                vals[i] = 0;
            } else {
                vals[i] = match c {
                    b'A'..=b'Z' => c - b'A',
                    b'a'..=b'z' => c - b'a' + 26,
                    b'0'..=b'9' => c - b'0' + 52,
                    b'+' | b'-' => 62,
                    b'/' | b'_' => 63,
                    _ => return None,
                };
            }
        }
        let triple = ((vals[0] as u32) << 18)
            | ((vals[1] as u32) << 12)
            | ((vals[2] as u32) << 6)
            | (vals[3] as u32);
        out.push(((triple >> 16) & 0xFF) as u8);
        if pad < 2 {
            out.push(((triple >> 8) & 0xFF) as u8);
        }
        if pad < 1 {
            out.push((triple & 0xFF) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::net::{IpAddr, Ipv4Addr, SocketAddrV4};
    use tt_proto::BitField;

    #[test]
    fn test_adaptive_pipelining_scales_up_and_backs_off() {
        let mut pipe = AdaptivePipeline::new();
        assert!(pipe.limit() >= MIN_PIPELINE_DEPTH);
        for _ in 0..80 {
            pipe.on_block_received(16_384, Duration::from_millis(12));
        }
        assert!(pipe.limit() >= 24);
        pipe.on_snub_or_choke();
        assert_eq!(pipe.limit(), MIN_PIPELINE_DEPTH);
    }

    #[test]
    fn test_ip_filter_cidr_and_p2p_ranges() {
        let rules = "
# Comment ignored
192.168.100.0/24
BadPeerRange:10.20.0.1-10.20.0.50
203.0.113.7
";
        let filter = IpFilter::parse(rules);
        assert!(filter.is_blocked(IpAddr::V4(Ipv4Addr::new(192, 168, 100, 42))));
        assert!(!filter.is_blocked(IpAddr::V4(Ipv4Addr::new(192, 168, 101, 1))));
        assert!(filter.is_blocked(IpAddr::V4(Ipv4Addr::new(10, 20, 0, 25))));
        assert!(filter.is_blocked(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7))));
    }

    #[test]
    fn test_selective_files_and_sequential_streaming_order() {
        let torrent_raw = TorrentMeta::build_torrent_bytes(
            "stream_bundle",
            16_384,
            &[
                (&["01_sample.mp4"], &[0x11u8; 40_000]),
                (&["02_unwanted.bin"], &[0x22u8; 32_768]),
            ],
            &[],
            &[],
        );
        let meta = Arc::new(TorrentMeta::from_torrent_bytes(&torrent_raw).unwrap());
        let bf_all = BitField::new_full(meta.num_pieces());

        // Select ONLY file 0 (pieces 0, 1, 2) and enable sequential mode
        let mut picker = PiecePicker::new(
            Arc::clone(&meta),
            BitField::new_empty(meta.num_pieces()),
            Some(&[0]),
            true,
        );
        picker.add_peer_bitfield(&bf_all);

        let reqs = picker.pick_blocks(1, &bf_all, 10);
        // Must pick pieces 0, 1, 2 sequentially and NEVER pick piece 3/4 belonging only to file 1
        assert!(!reqs.is_empty());
        assert_eq!(reqs[0].piece, 0);
        assert!(reqs.iter().all(|r| r.piece <= 2));
        assert_eq!(picker.wanted_total_bytes(), 40_000);
    }

    #[test]
    fn test_rarest_first_and_fast_endgame_cancels() {
        let torrent_raw = TorrentMeta::build_torrent_bytes(
            "picker_demo.bin",
            32_768,
            &[(&[], &[0x5Au8; 98_304])],
            &[],
            &[],
        );
        let meta = Arc::new(TorrentMeta::from_torrent_bytes(&torrent_raw).unwrap());
        let mut picker = PiecePicker::new(Arc::clone(&meta), BitField::new_empty(3), None, false);

        let bf_all = BitField::new_full(3);
        let mut bf_p2 = BitField::new_empty(3);
        bf_p2.set(0, true);
        bf_p2.set(2, true);

        picker.add_peer_bitfield(&bf_all);
        picker.add_peer_bitfield(&bf_p2);

        let reqs_p1 = picker.pick_blocks(1, &bf_all, 2);
        assert_eq!(reqs_p1.len(), 2);
        assert_eq!(reqs_p1[0].piece, 1);

        picker.complete_verification(1, true);
        picker.complete_verification(2, true);
        assert!(picker.is_endgame());

        let eg_p1 = picker.pick_blocks(1, &bf_all, 2);
        let eg_p2 = picker.pick_blocks(2, &bf_p2, 2);
        assert_eq!(eg_p1[0].piece, 0);
        assert_eq!(eg_p2[0].piece, 0);

        let outcome = picker.receive_block(1, 0, 0, &[0x5Au8; 16_384]);
        assert_eq!(outcome.cancel_peers.len(), 1);
        assert_eq!(outcome.cancel_peers[0].0, 2);
        assert_eq!(outcome.cancel_peers[0].1.piece, 0);
        assert_eq!(outcome.cancel_peers[0].1.begin, 0);
    }

    #[tokio::test]
    async fn test_end_to_end_loopback_swarm_and_magnet_ut_metadata() {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base_tmp = env::temp_dir().join(format!("tt_e2e_{uniq}"));
        let seed_dir = base_tmp.join("seed_data");
        let leech_dir = base_tmp.join("leech_data");
        let magnet_dir = base_tmp.join("magnet_data");

        let file1: Vec<u8> = (0..45_000u32).map(|i| (i % 251) as u8).collect();
        let file2: Vec<u8> = (0..38_000u32).map(|i| ((i * 7) % 253) as u8).collect();
        let torrent_bytes = TorrentMeta::build_torrent_bytes(
            "turbotorrent_suite",
            16_384,
            &[
                (&["alpha", "data1.bin"], &file1),
                (&["beta", "data2.bin"], &file2),
            ],
            &[],
            &[],
        );
        let meta = TorrentMeta::from_torrent_bytes(&torrent_bytes).unwrap();

        let seed_f1 = seed_dir.join("turbotorrent_suite").join("alpha").join("data1.bin");
        let seed_f2 = seed_dir.join("turbotorrent_suite").join("beta").join("data2.bin");
        std::fs::create_dir_all(seed_f1.parent().unwrap()).unwrap();
        std::fs::create_dir_all(seed_f2.parent().unwrap()).unwrap();
        std::fs::write(&seed_f1, &file1).unwrap();
        std::fs::write(&seed_f2, &file2).unwrap();

        let seeder_engine = TorrentEngine::start(Some(base_tmp.join("cfg_seed")))
            .await
            .unwrap();
        let seed_handle = seeder_engine
            .add_torrent_bytes(&torrent_bytes, seed_dir.clone())
            .await
            .unwrap();
        assert_eq!(seed_handle.summary().state, TorrentState::Seeding);
        let seeder_addr = SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::LOCALHOST,
            seeder_engine.listen_port(),
        ));

        let leech_engine = TorrentEngine::start(Some(base_tmp.join("cfg_leech")))
            .await
            .unwrap();
        let leech_handle = leech_engine
            .add_torrent_bytes(&torrent_bytes, leech_dir.clone())
            .await
            .unwrap();
        leech_engine
            .inject_peers(&leech_handle.id, vec![seeder_addr])
            .await
            .unwrap();

        let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
        loop {
            let sum = leech_handle.summary();
            if sum.state == TorrentState::Seeding {
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "Leecher #1 timed out at progress {:.2}%",
                sum.progress * 100.0
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        let got_f1 =
            std::fs::read(leech_dir.join("turbotorrent_suite").join("alpha").join("data1.bin"))
                .unwrap();
        let got_f2 =
            std::fs::read(leech_dir.join("turbotorrent_suite").join("beta").join("data2.bin"))
                .unwrap();
        assert_eq!(got_f1, file1);
        assert_eq!(got_f2, file2);

        let magnet_engine = TorrentEngine::start(Some(base_tmp.join("cfg_magnet")))
            .await
            .unwrap();
        let magnet_uri = format!(
            "magnet:?xt=urn:btih:{}&dn=turbotorrent_suite&x.pe={}",
            meta.info_hash_hex(),
            seeder_addr
        );
        let mag_summary = magnet_engine
            .add_torrent(AddTorrentRequest {
                magnet_uri: Some(magnet_uri),
                download_dir: Some(magnet_dir.to_string_lossy().into_owned()),
                ..Default::default()
            })
            .await
            .unwrap();

        let deadline2 = tokio::time::Instant::now() + Duration::from_secs(12);
        loop {
            let list = magnet_engine.list_torrents().await;
            let cur = list.iter().find(|t| t.id == mag_summary.id).unwrap();
            if cur.state == TorrentState::Seeding {
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline2,
                "Magnet leecher timed out in state {:?} at {:.2}%",
                cur.state,
                cur.progress * 100.0
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        let mag_f1 =
            std::fs::read(magnet_dir.join("turbotorrent_suite").join("alpha").join("data1.bin"))
                .unwrap();
        assert_eq!(mag_f1, file1);

        seeder_engine.shutdown().await;
        leech_engine.shutdown().await;
        magnet_engine.shutdown().await;
        let _ = std::fs::remove_dir_all(&base_tmp);
    }

    #[tokio::test]
    async fn test_session_persistence_and_restore_across_engine_restart() {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base_tmp = env::temp_dir().join(format!("tt_persist_{uniq}"));
        let cfg_dir = base_tmp.join("cfg");
        let dl_dir = base_tmp.join("downloads");
        std::fs::create_dir_all(&dl_dir).unwrap();

        let torrent_bytes = TorrentMeta::build_torrent_bytes(
            "persist_item",
            16_384,
            &[(&[], &[0x33u8; 32_768])],
            &[],
            &[],
        );
        let t_path = base_tmp.join("persist_item.torrent");
        std::fs::write(&t_path, &torrent_bytes).unwrap();

        let engine1 = TorrentEngine::start(Some(cfg_dir.clone())).await.unwrap();
        let added = engine1
            .add_torrent(AddTorrentRequest {
                torrent_path: Some(t_path.to_string_lossy().into_owned()),
                download_dir: Some(dl_dir.to_string_lossy().into_owned()),
                sequential: true,
                ..Default::default()
            })
            .await
            .unwrap();
        engine1.pause_torrent(&added.id).await.unwrap();
        assert_eq!(engine1.list_torrents().await.len(), 1);
        engine1.shutdown().await;

        let engine2 = TorrentEngine::start(Some(cfg_dir)).await.unwrap();
        let restored = engine2.list_torrents().await;
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].id, added.id);
        assert_eq!(restored[0].state, TorrentState::Paused);
        assert!(restored[0].sequential);
        engine2.shutdown().await;
        let _ = std::fs::remove_dir_all(&base_tmp);
    }

    #[test]
    fn test_file_priorities_0_1_7_in_picker() {
        let torrent_raw = TorrentMeta::build_torrent_bytes(
            "prio_bundle",
            16_384,
            &[
                (&["skip.bin"], &[0x00u8; 32_768]),   // pieces 0, 1 -> priority 0 (skip)
                (&["norm.bin"], &[0x11u8; 32_768]),   // pieces 2, 3 -> priority 1 (normal)
                (&["high.bin"], &[0x77u8; 32_768]),   // pieces 4, 5 -> priority 7 (high)
            ],
            &[],
            &[],
        );
        let meta = Arc::new(TorrentMeta::from_torrent_bytes(&torrent_raw).unwrap());
        let mut picker = PiecePicker::new_with_priorities(
            Arc::clone(&meta),
            BitField::new_empty(meta.num_pieces()),
            None,
            Some(&[0, 1, 7]),
            false,
        );
        let bf_all = BitField::new_full(meta.num_pieces());
        picker.add_peer_bitfield(&bf_all);

        let reqs = picker.pick_blocks(1, &bf_all, 10);
        assert!(!reqs.is_empty());
        // Must pick high-priority file 2 pieces (4, 5) first!
        assert!(reqs[0].piece == 4 || reqs[0].piece == 5);
        // Must NEVER pick skipped file 0 pieces (0, 1)
        assert!(reqs.iter().all(|r| r.piece >= 2));
        assert_eq!(picker.wanted_total_bytes(), 65_536);
    }

    #[tokio::test]
    async fn test_bad_peer_ban_after_two_hash_failures_and_self_filter() {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base_tmp = env::temp_dir().join(format!("tt_ban_test_{uniq}"));
        let dl_dir = base_tmp.join("dl");
        std::fs::create_dir_all(&dl_dir).unwrap();

        let torrent_bytes = TorrentMeta::build_torrent_bytes(
            "ban_target.bin",
            16_384,
            &[(&[], &[0x12u8; 32_768])],
            &[],
            &[],
        );
        let meta = TorrentMeta::from_torrent_bytes(&torrent_bytes).unwrap();
        let ih = meta.info_hash;

        // Spin up a rogue peer that always serves garbage data for every requested block
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let rogue_addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            use futures::{SinkExt, StreamExt};
            use tokio::io::AsyncWriteExt;
            use tokio_util::codec::Framed;
            use tt_proto::{Handshake, PeerCodec, PeerMessage};

            while let Ok((mut sock, _)) = listener.accept().await {
                let mut rx_hs = [0u8; HANDSHAKE_LEN];
                if sock.read_exact(&mut rx_hs).await.is_err() {
                    continue;
                }
                let mut rogue_pid = *b"-XX0001-999999999999";
                rogue_pid[19] ^= 1;
                let _ = sock.write_all(&Handshake::new(ih, rogue_pid).to_bytes()).await;
                let mut framed = Framed::new(sock, PeerCodec);
                let _ = framed.send(PeerMessage::HaveAll).await;
                let _ = framed.send(PeerMessage::Unchoke).await;
                while let Some(Ok(msg)) = framed.next().await {
                    if let PeerMessage::Request { index, begin, length } = msg {
                        let corrupt = bytes::Bytes::from(vec![0xFFu8; length as usize]);
                        if framed
                            .send(PeerMessage::Piece {
                                index,
                                begin,
                                block: corrupt,
                            })
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            }
        });

        let engine = TorrentEngine::start(Some(base_tmp.join("cfg"))).await.unwrap();
        let h = engine.add_torrent_bytes(&torrent_bytes, dl_dir).await.unwrap();
        engine.inject_peers(&h.id, vec![rogue_addr]).await.unwrap();

        let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
        loop {
            let snap = engine.build_ws_snapshot().await;
            if snap.banned_peers_count >= 1 {
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "Expected rogue peer IP to be banned after 2 hash failures"
            );
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
        engine.shutdown().await;
        let _ = std::fs::remove_dir_all(&base_tmp);
    }

    #[tokio::test]
    async fn test_queue_limits_and_reordering() {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base_tmp = env::temp_dir().join(format!("tt_queue_{uniq}"));
        let dl_dir = base_tmp.join("dl");
        std::fs::create_dir_all(&dl_dir).unwrap();

        let engine = TorrentEngine::start(Some(base_tmp.join("cfg"))).await.unwrap();
        let mut cfg = engine.get_config().await;
        cfg.max_active_downloads = 1;
        cfg.enable_public_trackers = false;
        cfg.enable_dht = false;
        engine.update_config(cfg).await.unwrap();

        let t1 = TorrentMeta::build_torrent_bytes("q_first", 16_384, &[(&[], &[1u8; 32_768])], &[], &[]);
        let t2 = TorrentMeta::build_torrent_bytes("q_second", 16_384, &[(&[], &[2u8; 32_768])], &[], &[]);
        let p1 = base_tmp.join("t1.torrent");
        let p2 = base_tmp.join("t2.torrent");
        std::fs::write(&p1, &t1).unwrap();
        std::fs::write(&p2, &t2).unwrap();

        let s1 = engine
            .add_torrent(AddTorrentRequest {
                torrent_path: Some(p1.to_string_lossy().into_owned()),
                ..Default::default()
            })
            .await
            .unwrap();
        let s2 = engine
            .add_torrent(AddTorrentRequest {
                torrent_path: Some(p2.to_string_lossy().into_owned()),
                ..Default::default()
            })
            .await
            .unwrap();

        tokio::time::sleep(Duration::from_millis(120)).await;
        let list = engine.list_torrents().await;
        assert_eq!(list[0].id, s1.id);
        assert_eq!(list[0].state, TorrentState::Downloading);
        assert_eq!(list[1].id, s2.id);
        assert_eq!(list[1].state, TorrentState::Queued);

        // Move s2 up -> s2 becomes Downloading and s1 becomes Queued!
        let reordered = engine.move_in_queue(&s2.id, "up").await.unwrap();
        tokio::time::sleep(Duration::from_millis(120)).await;
        let after = engine.list_torrents().await;
        assert_eq!(reordered[0].id, s2.id);
        assert_eq!(after[0].state, TorrentState::Downloading);
        assert_eq!(after[1].state, TorrentState::Queued);

        engine.shutdown().await;
        let _ = std::fs::remove_dir_all(&base_tmp);
    }

    #[tokio::test]
    async fn test_force_recheck_and_move_storage() {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base_tmp = env::temp_dir().join(format!("tt_recheck_move_{uniq}"));
        let dir_a = base_tmp.join("dir_a");
        let dir_b = base_tmp.join("dir_b");
        std::fs::create_dir_all(&dir_a).unwrap();

        let payload = vec![0x66u8; 32_768];
        let torrent_bytes = TorrentMeta::build_torrent_bytes(
            "movable.bin",
            16_384,
            &[(&[], &payload)],
            &[],
            &[],
        );
        std::fs::write(dir_a.join("movable.bin"), &payload).unwrap();

        let engine = TorrentEngine::start(Some(base_tmp.join("cfg"))).await.unwrap();
        let handle = engine
            .add_torrent_bytes(&torrent_bytes, dir_a.clone())
            .await
            .unwrap();
        assert_eq!(handle.summary().state, TorrentState::Seeding);

        // Corrupt the file on disk and trigger Force Recheck -> must drop back to Downloading at 0%
        std::fs::write(dir_a.join("movable.bin"), vec![0x99u8; 32_768]).unwrap();
        engine.force_recheck(&handle.id).await.unwrap();
        tokio::time::sleep(Duration::from_millis(700)).await;
        let det_bad = engine.get_details(&handle.id).await.unwrap();
        assert_eq!(det_bad.pieces_completed, 0);
        assert_eq!(det_bad.summary.state, TorrentState::Downloading);

        // Restore valid file, recheck -> 100% Seeding, then move storage to dir_b
        std::fs::write(dir_a.join("movable.bin"), &payload).unwrap();
        engine.force_recheck(&handle.id).await.unwrap();
        tokio::time::sleep(Duration::from_millis(700)).await;
        let det_ok = engine.get_details(&handle.id).await.unwrap();
        assert_eq!(det_ok.pieces_completed, 2);
        assert_eq!(det_ok.summary.state, TorrentState::Seeding);

        let moved_sum = engine
            .move_torrent_storage(&handle.id, dir_b.to_string_lossy().into_owned())
            .await
            .unwrap();
        assert_eq!(
            PathBuf::from(&moved_sum.download_dir),
            dir_b
        );
        assert_eq!(std::fs::read(dir_b.join("movable.bin")).unwrap(), payload);

        engine.shutdown().await;
        let _ = std::fs::remove_dir_all(&base_tmp);
    }

    #[tokio::test]
    async fn test_parallel_search_aggregator_with_mock_http_server() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let search_path = env::temp_dir().join(format!("tt_search_{uniq}.json"));
        let manager = SearchManager::load(search_path.clone());

        // Start a mock HTTP server answering Torznab XML (plus one HTTP 500 error route)
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            for _ in 0..4 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    if req.contains("/bad") {
                        let resp = "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 5\r\n\r\nerror";
                        let _ = sock.write_all(resp.as_bytes()).await;
                    } else if req.contains("/json") {
                        let body = r#"{"results":[{"title":"Arch Linux ISO (JSON)","magnet":"magnet:?xt=urn:btih:1111111111111111111111111111111111111111","size_bytes":950000000,"seeders":300,"leechers":12}]}"#;
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                    } else {
                        let body = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
  <channel>
    <item>
      <title>Arch Linux ISO (Torznab Low)</title>
      <link>magnet:?xt=urn:btih:1111111111111111111111111111111111111111</link>
      <torznab:attr name="seeders" value="40" />
      <torznab:attr name="leechers" value="3" />
      <torznab:attr name="size" value="950000000" />
    </item>
    <item>
      <title>Fedora Workstation ISO</title>
      <link>magnet:?xt=urn:btih:2222222222222222222222222222222222222222</link>
      <torznab:attr name="seeders" value="120" />
      <torznab:attr name="peers" value="140" />
      <torznab:attr name="size" value="2100000000" />
    </item>
  </channel>
</rss>"#;
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/xml\r\nContent-Length: {}\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                    }
                });
            }
        });

        manager
            .update_providers(vec![
                SearchProvider {
                    id: "tz".into(),
                    name: "Mock Torznab".into(),
                    kind: SearchProviderKind::Torznab,
                    url: format!("http://127.0.0.1:{port}/api"),
                    api_key: "secret".into(),
                    enabled: true,
                    builtin: false,
                },
                SearchProvider {
                    id: "js".into(),
                    name: "Mock JSON".into(),
                    kind: SearchProviderKind::Json,
                    url: format!("http://127.0.0.1:{port}/json"),
                    api_key: String::new(),
                    enabled: true,
                    builtin: false,
                },
                SearchProvider {
                    id: "failing".into(),
                    name: "Broken Provider".into(),
                    kind: SearchProviderKind::Torznab,
                    url: format!("http://127.0.0.1:{port}/bad"),
                    api_key: String::new(),
                    enabled: true,
                    builtin: false,
                },
            ])
            .await;

        let resp = manager
            .search(SearchQueryRequest {
                query: "linux".into(),
                sort_by: "seeders".into(),
                ..Default::default()
            })
            .await;

        assert_eq!(resp.errors.len(), 1);
        assert_eq!(resp.errors[0].provider_id, "failing");
        assert_eq!(resp.results.len(), 2);
        // Arch duplicate kept highest seeders (300 > 40) and sorted first
        assert_eq!(resp.results[0].seeders, 300);
        assert_eq!(resp.results[0].title, "Arch Linux ISO (JSON)");
        assert_eq!(resp.results[1].seeders, 120);
        assert_eq!(resp.results[1].leechers, 20);

        let _ = std::fs::remove_file(&search_path);
    }

    #[tokio::test]
    async fn test_incomplete_dir_auto_move_on_completion() {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base_tmp = env::temp_dir().join(format!("tt_inc_move_{uniq}"));
        let seeder_dir = base_tmp.join("seed");
        let inc_dir = base_tmp.join("incomplete");
        let final_dir = base_tmp.join("complete");
        std::fs::create_dir_all(&seeder_dir).unwrap();
        std::fs::create_dir_all(&inc_dir).unwrap();
        std::fs::create_dir_all(&final_dir).unwrap();

        let payload = vec![0x42u8; 32_768];
        let torrent_bytes = TorrentMeta::build_torrent_bytes(
            "auto_moved.bin",
            16_384,
            &[(&[], &payload)],
            &[],
            &[],
        );
        std::fs::write(seeder_dir.join("auto_moved.bin"), &payload).unwrap();
        let torrent_file = base_tmp.join("auto_moved.torrent");
        std::fs::write(&torrent_file, &torrent_bytes).unwrap();

        let seeder = TorrentEngine::start(Some(base_tmp.join("cfg_seed")))
            .await
            .unwrap();
        let seeder_port = seeder.listen_port();
        seeder
            .add_torrent_bytes(&torrent_bytes, seeder_dir.clone())
            .await
            .unwrap();

        let leecher = TorrentEngine::start(Some(base_tmp.join("cfg_leech")))
            .await
            .unwrap();
        let mut cfg = leecher.get_config().await;
        cfg.download_dir = final_dir.to_string_lossy().into_owned();
        cfg.incomplete_dir = inc_dir.to_string_lossy().into_owned();
        cfg.enable_dht = false;
        cfg.enable_public_trackers = false;
        leecher.update_config(cfg).await.unwrap();

        let added = leecher
            .add_torrent(AddTorrentRequest {
                torrent_path: Some(torrent_file.to_string_lossy().into_owned()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(PathBuf::from(&added.download_dir), inc_dir);

        let peer_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, seeder_port));
        leecher
            .inject_peers(&added.id, vec![peer_addr])
            .await
            .unwrap();

        let mut finished = false;
        for _ in 0..80 {
            tokio::time::sleep(Duration::from_millis(120)).await;
            let moved = leecher.process_incomplete_moves().await;
            if moved > 0 || final_dir.join("auto_moved.bin").exists() {
                finished = true;
                break;
            }
        }
        assert!(finished, "completed download was not moved from incomplete_dir to final_dir");
        assert_eq!(
            std::fs::read(final_dir.join("auto_moved.bin")).unwrap(),
            payload
        );
        let det = leecher.get_details(&added.id).await.unwrap();
        assert_eq!(PathBuf::from(&det.summary.download_dir), final_dir);

        leecher.shutdown().await;
        seeder.shutdown().await;
        let _ = std::fs::remove_dir_all(&base_tmp);
    }

    #[tokio::test]
    async fn test_live_port_rebind_and_vpn_killswitch() {
        let base_tmp = std::env::temp_dir().join(format!(
            "tt_rebind_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::create_dir_all(&base_tmp);

        let eng = TorrentEngine::start(Some(base_tmp.clone())).await.unwrap();
        let initial_port = eng.listen_port();
        assert!(initial_port > 0);

        // Pick an ephemeral free port to rebind to live via update_config
        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let next_port = probe.local_addr().unwrap().port();
        drop(probe);

        let mut cfg = eng.get_config().await;
        cfg.listen_port = next_port;
        cfg.enable_dht = false;
        cfg.write_cache_mb = 64;
        let updated = eng.update_config(cfg).await.unwrap();
        assert_eq!(updated.listen_port, next_port);
        assert_eq!(eng.listen_port(), next_port);
        assert_eq!(updated.write_cache_mb, 64);

        // Binding a missing interface must engage killswitch and drop bound IP
        let mut ks_cfg = updated.clone();
        ks_cfg.bind_interface = "nonexistent-vpn-if-9999".to_string();
        let _ = eng.update_config(ks_cfg).await.unwrap();
        let snap = eng.build_ws_snapshot().await;
        assert!(snap.killswitch_active);
        assert!(snap.bound_interface_ip.is_none());

        eng.shutdown().await;
        let _ = std::fs::remove_dir_all(&base_tmp);
    }

    #[tokio::test]
    async fn test_token_bucket_bandwidth_pacing() {
        let limiter = SharedBandwidthLimiter::new(100, 100); // 100 KiB/s
        let t0 = std::time::Instant::now();
        // First 25 KiB bursts within 250ms bucket credit, next 40 KiB paces past ~390ms total minus 250ms credit -> >= 120ms
        limiter.consume_dl(25_600).await;
        limiter.consume_dl(40_960).await;
        let elapsed = t0.elapsed();
        assert!(
            elapsed >= Duration::from_millis(120),
            "expected monotonic pacing >= 120ms, got {:?}",
            elapsed
        );
    }
}

pub fn is_allowed_update_download_url(url: &str) -> bool {
    url.starts_with("https://github.com/")
        || url.starts_with("https://objects.githubusercontent.com/")
}

fn pick_release_assets(
    val: &serde_json::Value,
) -> (Option<String>, Option<String>, u64, Option<String>) {
    let mut asset_name = None;
    let mut asset_url = None;
    let mut asset_size = 0u64;
    let mut sha256_url = None;

    if let Some(assets) = val.get("assets").and_then(|v| v.as_array()) {
        for a in assets {
            let name = a.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
            let url = a
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if name.is_empty() || !is_allowed_update_download_url(url) {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            if lower.starts_with("turbotorrent-portable-") && lower.ends_with(".exe") {
                asset_name = Some(name.to_string());
                asset_url = Some(url.to_string());
                asset_size = a.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            } else if lower == "sha256sums.txt" {
                sha256_url = Some(url.to_string());
            }
        }
    }
    (asset_name, asset_url, asset_size, sha256_url)
}

fn sanitize_update_version(v: &str) -> String {
    let s: String = v
        .trim()
        .trim_start_matches(['v', 'V'])
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-' || *c == '_')
        .collect();
    if s.is_empty() {
        "latest".to_string()
    } else {
        s
    }
}

pub fn verify_pe_magic(path: &std::path::Path) -> Result<(), String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)
        .map_err(|e| format!("Nie udało się odczytać pliku EXE ({e})."))?;
    let mut buf = [0u8; 2];
    f.read_exact(&mut buf)
        .map_err(|_| "Pobrany plik nie jest prawidłowym programem Windows (EXE).".to_string())?;
    if &buf != b"MZ" {
        return Err("Pobrany plik nie jest prawidłowym programem Windows (EXE).".into());
    }
    Ok(())
}

pub fn parse_sha256_sum(sums_text: &str, file_name: &str) -> Option<String> {
    let target = file_name.trim().to_ascii_lowercase();
    for line in sums_text.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let mut parts = t.splitn(2, char::is_whitespace);
        let hash = parts.next()?.trim();
        let rest = parts.next()?.trim().trim_start_matches('*').trim();
        if hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && rest.to_ascii_lowercase() == target
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn parse_certutil_sha256(stdout: &str) -> Option<String> {
    for line in stdout.lines() {
        let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
        if compact.len() == 64 && compact.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(compact.to_ascii_lowercase());
        }
    }
    None
}

fn compute_file_sha256(path: &std::path::Path) -> Result<String, String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let out = std::process::Command::new("certutil.exe")
            .arg("-hashfile")
            .arg(path)
            .arg("SHA256")
            .creation_flags(0x0800_0000)
            .output()
            .map_err(|e| format!("Nie udało się uruchomić weryfikacji SHA-256 ({e})."))?;
        if !out.status.success() {
            return Err("Weryfikacja SHA-256 zakończyła się błędem.".into());
        }
        parse_certutil_sha256(&String::from_utf8_lossy(&out.stdout))
            .ok_or_else(|| "Nie udało się odczytać sumy SHA-256 pobranego pliku.".into())
    }
    #[cfg(not(windows))]
    {
        let out = std::process::Command::new("sha256sum")
            .arg(path)
            .output()
            .map_err(|e| format!("Nie udało się uruchomić sha256sum ({e})."))?;
        if !out.status.success() {
            return Err("Weryfikacja SHA-256 zakończyła się błędem.".into());
        }
        String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .next()
            .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(|h| h.to_ascii_lowercase())
            .ok_or_else(|| "Nie udało się odczytać sumy SHA-256 pobranego pliku.".into())
    }
}

#[cfg(test)]
mod updater_tests {
    use super::*;

    #[test]
    fn test_pick_release_assets_and_sha_parsing() {
        let json = serde_json::json!({
            "assets": [
                {
                    "name": "TurboTorrent-Setup-1.0.1.exe",
                    "size": 100,
                    "browser_download_url": "https://github.com/Przemo320/turbotorrent/releases/download/v1.0.1/TurboTorrent-Setup-1.0.1.exe"
                },
                {
                    "name": "TurboTorrent-Portable-1.0.1.exe",
                    "size": 9500,
                    "browser_download_url": "https://github.com/Przemo320/turbotorrent/releases/download/v1.0.1/TurboTorrent-Portable-1.0.1.exe"
                },
                {
                    "name": "SHA256SUMS.txt",
                    "size": 195,
                    "browser_download_url": "https://github.com/Przemo320/turbotorrent/releases/download/v1.0.1/SHA256SUMS.txt"
                },
                {
                    "name": "TurboTorrent-Portable-9.9.9.exe",
                    "size": 123,
                    "browser_download_url": "https://evil.example/fake.exe"
                }
            ]
        });
        let (name, url, size, sha) = pick_release_assets(&json);
        assert_eq!(name.as_deref(), Some("TurboTorrent-Portable-1.0.1.exe"));
        assert!(url.is_some());
        assert_eq!(size, 9500);
        assert!(sha.is_some());

        let sums = "4EEC20DC15AB3AAD985A5E19A836845E03EA9131052D4042E6F114259BE6BF91  TurboTorrent-Portable-1.0.1.exe\n";
        assert_eq!(
            parse_sha256_sum(sums, "TurboTorrent-Portable-1.0.1.exe").as_deref(),
            Some("4eec20dc15ab3aad985a5e19a836845e03ea9131052d4042e6f114259be6bf91")
        );

        let certutil_out = "SHA256 hash of file:\r\n4eec 20dc 15ab 3aad 985a 5e19 a836 845e 03ea 9131 052d 4042 e6f1 1425 9be6 bf91\r\nCertUtil: ok\r\n";
        assert_eq!(
            parse_certutil_sha256(certutil_out).as_deref(),
            Some("4eec20dc15ab3aad985a5e19a836845e03ea9131052d4042e6f114259be6bf91")
        );
    }
}
