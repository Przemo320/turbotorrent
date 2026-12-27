use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use futures::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpSocket;
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;
use tokio_util::codec::Framed;
use tt_discovery::{
    percent_encode_bytes, AnnounceEvent, AnnounceParams, DhtNode, LpdService, TrackerClient,
    UtpMultiplexer, WebSeedClient,
};
use tt_proto::{
    connect_mse, BitField, ExtendedHandshake, Handshake, MagnetUri, PeerCodec, PeerMessage,
    TorrentMeta, UtMetadataMsg, UtPexMsg, HANDSHAKE_LEN, LOCAL_EXT_UT_METADATA, LOCAL_EXT_UT_PEX,
    METADATA_PIECE_SIZE,
};
use tt_storage::{format_disk_error_pl, StorageError, TorrentStorage};

const MAX_HALF_OPEN_PER_TORRENT: usize = 96;
const MAX_WEBSEED_CONCURRENCY: usize = 8;

const DEFAULT_PUBLIC_TRACKERS: &[&str] = &[
    "udp://tracker.opentrackr.org:1337/announce",
    "udp://open.stealth.si:80/announce",
    "udp://tracker.torrent.eu.org:451/announce",
    "udp://tracker.openbittorrent.com:6969/announce",
    "udp://exodus.desync.com:6969/announce",
];

use crate::ip_filter::IpFilter;
use crate::picker::{BlockRequest, PiecePicker};
use crate::types::{
    AdaptivePipeline, EngineConfig, FileDetail, PeerDetail, SpeedPoint, TorrentDetails,
    TorrentState, TorrentSummary, TrackerDetail, UpdateTorrentOptions,
};

pub trait AsyncByteStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> AsyncByteStream for T {}
pub type BoxedPeerStream = Box<dyn AsyncByteStream>;

#[derive(Debug, Default)]
struct BucketState {
    rate_bps: u64,
    next_free_ns: u64,
}

impl BucketState {
    fn schedule(&mut self, bytes: usize, now_ns: u64) -> Option<Duration> {
        if self.rate_bps == 0 || bytes == 0 {
            return None;
        }
        let min_start = now_ns.saturating_sub(250_000_000);
        let start_ns = self.next_free_ns.max(min_start);
        let cost_ns = (bytes as u128)
            .saturating_mul(1_000_000_000)
            .checked_div(self.rate_bps as u128)
            .unwrap_or(0) as u64;
        self.next_free_ns = start_ns.saturating_add(cost_ns);
        let wait_ns = start_ns.saturating_sub(now_ns).min(2_000_000_000);
        (wait_ns > 500_000).then(|| Duration::from_nanos(wait_ns))
    }

    fn set_rate_bps(&mut self, bps: u64, now_ns: u64) {
        self.rate_bps = bps;
        self.next_free_ns = self.next_free_ns.min(now_ns);
    }
}

/// Shared monotonic token-bucket rate limiter for global and per-torrent pacing.
#[derive(Debug)]
pub struct SharedBandwidthLimiter {
    start: Instant,
    dl: StdMutex<BucketState>,
    ul: StdMutex<BucketState>,
}

impl Default for SharedBandwidthLimiter {
    fn default() -> Self {
        Self::new(0, 0)
    }
}

impl SharedBandwidthLimiter {
    pub fn new(max_dl_kbps: u64, max_ul_kbps: u64) -> Self {
        Self {
            start: Instant::now(),
            dl: StdMutex::new(BucketState {
                rate_bps: max_dl_kbps.saturating_mul(1024),
                next_free_ns: 0,
            }),
            ul: StdMutex::new(BucketState {
                rate_bps: max_ul_kbps.saturating_mul(1024),
                next_free_ns: 0,
            }),
        }
    }

    pub fn update_limits(&self, max_dl_kbps: u64, max_ul_kbps: u64) {
        let now_ns = self.start.elapsed().as_nanos() as u64;
        if let Ok(mut guard) = self.dl.lock() {
            guard.set_rate_bps(max_dl_kbps.saturating_mul(1024), now_ns);
        }
        if let Ok(mut guard) = self.ul.lock() {
            guard.set_rate_bps(max_ul_kbps.saturating_mul(1024), now_ns);
        }
    }

    pub fn reset_half_second_budget(&self) {}

    async fn consume_bucket(start: Instant, bucket: &StdMutex<BucketState>, bytes: usize) {
        if bytes == 0 {
            return;
        }
        let mut remaining = bytes;
        while remaining > 0 {
            let chunk = remaining.min(65_536);
            remaining -= chunk;
            let delay = {
                let Ok(mut guard) = bucket.lock() else {
                    return;
                };
                let now_ns = start.elapsed().as_nanos() as u64;
                guard.schedule(chunk, now_ns)
            };
            if let Some(d) = delay {
                tokio::time::sleep(d).await;
            }
        }
    }

    pub async fn consume_dl(&self, bytes: usize) {
        Self::consume_bucket(self.start, &self.dl, bytes).await;
    }

    pub async fn consume_ul(&self, bytes: usize) {
        Self::consume_bucket(self.start, &self.ul, bytes).await;
    }
}

pub enum SessionCommand {
    Pause,
    Resume,
    SetQueued(bool),
    Stop { delete_files: bool },
    AddIncomingPeer { stream: BoxedPeerStream, addr: SocketAddr, remote_hs: Handshake, source: String },
    InjectPeers { peers: Vec<SocketAddr>, source: String },
    UpdateConfig(EngineConfig),
    UpdateOptions(UpdateTorrentOptions),
    UpdateIpFilter(Arc<IpFilter>),
    SetKillSwitch { active: bool, bound_ip: Option<IpAddr> },
    Reannounce,
    AddTracker(String),
    ForceRecheck,
    MoveStorage { new_dir: PathBuf, reply: oneshot::Sender<Result<(), String>> },
}

enum InternalEvent {
    Cmd(SessionCommand),
    PeerHandshakeOk {
        uid: u64,
        addr: SocketAddr,
        source: String,
        remote_hs: Handshake,
        tx: mpsc::Sender<PeerMessage>,
    },
    PeerWire {
        uid: u64,
        msg: PeerMessage,
    },
    PeerClosed {
        uid: u64,
        addr: SocketAddr,
    },
    PieceVerified {
        piece: u32,
        valid: bool,
        contributors: Vec<u64>,
        disk_error: Option<String>,
    },
    WebSeedPiece {
        piece: u32,
        result: Result<Bytes, String>,
    },
    BlockUploaded {
        uid: u64,
        bytes: usize,
    },
    TrackerResult {
        url: String,
        status: String,
        peers: Vec<SocketAddr>,
        seeders: u32,
        leechers: u32,
        completed_downloads: u32,
        interval_secs: Option<u64>,
    },
    RecheckDone(Result<BitField, String>),
}

struct MetadataCollector {
    total_size: Option<usize>,
    pieces: Vec<Option<Bytes>>,
    requested: HashSet<u32>,
}

impl MetadataCollector {
    fn new() -> Self {
        Self {
            total_size: None,
            pieces: Vec::new(),
            requested: HashSet::new(),
        }
    }

    fn init_size(&mut self, size: usize) {
        if self.total_size.is_none() && size > 0 && size <= 16 * 1024 * 1024 {
            let count = size.div_ceil(METADATA_PIECE_SIZE);
            self.total_size = Some(size);
            self.pieces = vec![None; count];
        }
    }

    fn next_missing_piece(&mut self) -> Option<u32> {
        let count = self.pieces.len();
        for idx in 0..count {
            let p = idx as u32;
            if self.pieces[idx].is_none() && !self.requested.contains(&p) {
                self.requested.insert(p);
                return Some(p);
            }
        }
        for (idx, slot) in self.pieces.iter().enumerate() {
            if slot.is_none() {
                return Some(idx as u32);
            }
        }
        None
    }

    fn insert_piece(&mut self, piece: u32, total_size: usize, block: Bytes) -> Option<Vec<u8>> {
        self.init_size(total_size);
        let total = self.total_size?;
        let idx = piece as usize;
        if idx >= self.pieces.len() {
            return None;
        }
        self.pieces[idx] = Some(block);
        if self.pieces.iter().all(Option::is_some) {
            let mut out = Vec::with_capacity(total);
            for b in self.pieces.iter().flatten() {
                out.extend_from_slice(b);
            }
            if out.len() == total {
                return Some(out);
            }
            // Reset if size mismatched
            self.pieces = vec![None; self.pieces.len()];
            self.requested.clear();
        }
        None
    }
}

struct PeerState {
    uid: u64,
    addr: SocketAddr,
    source: String,
    client_name: String,
    tx: mpsc::Sender<PeerMessage>,
    bitfield: BitField,
    sent_have_all: bool,
    raw_wire_bitfield: Option<Bytes>,
    pending_haves: Vec<u32>,
    peer_choking: bool,
    am_interested: bool,
    am_choking: bool,
    peer_interested: bool,
    supports_fast: bool,
    peer_ut_metadata: Option<u8>,
    peer_ut_pex: Option<u8>,
    in_flight: HashMap<BlockRequest, Instant>,
    allowed_fast_set: HashSet<u32>,
    pipeline: AdaptivePipeline,
    connected_at: Instant,
    last_block_at: Instant,
    snubbed: bool,
    dl_bytes_window: u64,
    ul_bytes_window: u64,
    dl_bps: u64,
    ul_bps: u64,
    super_seed_offered_piece: Option<u32>,
    super_seed_offered_at: Instant,
}

#[derive(Clone)]
pub struct TorrentHandle {
    pub id: String,
    pub info_hash: [u8; 20],
    cmd_tx: mpsc::Sender<SessionCommand>,
    snapshot: Arc<RwLock<TorrentDetails>>,
}

impl TorrentHandle {
    pub fn summary(&self) -> TorrentSummary {
        self.snapshot.read().unwrap().summary.clone()
    }

    pub fn details(&self) -> TorrentDetails {
        self.snapshot.read().unwrap().clone()
    }

    pub async fn send(&self, cmd: SessionCommand) {
        let _ = self.cmd_tx.send(cmd).await;
    }
}

pub struct SessionSpawnArgs {
    pub meta: Option<Arc<TorrentMeta>>,
    pub magnet: Option<MagnetUri>,
    pub download_dir: PathBuf,
    pub peer_id: [u8; 20],
    pub config: EngineConfig,
    pub selected_files: Option<Vec<usize>>,
    pub file_priorities: Option<Vec<u8>>,
    pub sequential: bool,
    pub initial_paused: bool,
    pub initial_queued: bool,
    pub max_download_kbps: u64,
    pub max_upload_kbps: u64,
    pub ratio_limit: Option<f64>,
    pub seeding_time_limit_mins: Option<u64>,
    pub seeded_seconds: u64,
    pub super_seeding: bool,
    pub category: String,
    pub tags: Vec<String>,
    pub torrents_cache_dir: Option<PathBuf>,
    pub tracker_client: TrackerClient,
    pub dht: Arc<RwLock<Option<DhtNode>>>,
    pub lpd: Arc<RwLock<Option<LpdService>>>,
    pub utp: Arc<RwLock<Option<UtpMultiplexer>>>,
    pub webseed_client: WebSeedClient,
    pub limiter: Arc<SharedBandwidthLimiter>,
    pub ip_filter: Arc<IpFilter>,
    pub banned_ips: Arc<RwLock<HashSet<IpAddr>>>,
    pub initial_bound_ip: Option<IpAddr>,
    pub initial_killswitch: bool,
}

pub async fn spawn_torrent_session(args: SessionSpawnArgs) -> Result<TorrentHandle, crate::types::EngineError> {
    let (info_hash, initial_name, mut trackers, web_seeds, initial_peers) =
        if let Some(ref m) = args.meta {
            (
                m.info_hash,
                m.name.clone(),
                m.trackers.clone(),
                m.web_seeds.clone(),
                Vec::new(),
            )
        } else if let Some(ref mag) = args.magnet {
            let name = mag
                .display_name
                .clone()
                .unwrap_or_else(|| format!("magnet-{}", &mag.info_hash_hex()[..12]));
            (
                mag.info_hash,
                name,
                mag.trackers.clone(),
                mag.web_seeds.clone(),
                mag.peers.clone(),
            )
        } else {
            return Err(crate::types::EngineError::InvalidRequest(
                "either torrent metadata or magnet URI is required".into(),
            ));
        };

    let is_private = args.meta.as_ref().map(|m| m.is_private).unwrap_or(false);
    let is_loopback_test = trackers.is_empty()
        && !initial_peers.is_empty()
        && initial_peers.iter().all(|a| a.ip().is_loopback());
    if args.config.enable_public_trackers && !is_private && !is_loopback_test {
        for &pub_tr in DEFAULT_PUBLIC_TRACKERS {
            if !trackers.iter().any(|u| u.eq_ignore_ascii_case(pub_tr)) {
                trackers.push(pub_tr.to_string());
            }
        }
    }

    let id = hex::encode(info_hash);
    let added_at_unix = unix_secs();

    let (mut storage_opt, mut picker_opt, mut uploaded_total, initial_state) =
        if let Some(ref meta) = args.meta {
            let cache_bytes = args.config.write_cache_mb.saturating_mul(1024 * 1024);
            let (st, bf, up) = TorrentStorage::open_with_cache(
                Arc::clone(meta),
                args.download_dir.clone(),
                args.config.preallocate_files,
                cache_bytes,
            )
            .await?;
            let picker = PiecePicker::new_with_priorities(
                Arc::clone(meta),
                bf,
                args.selected_files.as_deref(),
                args.file_priorities.as_deref(),
                args.sequential,
            );
            let state = if args.initial_paused {
                TorrentState::Paused
            } else if args.initial_queued {
                TorrentState::Queued
            } else if picker.is_complete() {
                TorrentState::Seeding
            } else {
                TorrentState::Downloading
            };
            (Some(st), Some(picker), up, state)
        } else {
            let state = if args.initial_paused {
                TorrentState::Paused
            } else if args.initial_queued {
                TorrentState::Queued
            } else {
                TorrentState::FetchingMetadata
            };
            (None, None, 0u64, state)
        };

    let init_details = build_initial_details(
        &id,
        &initial_name,
        initial_state,
        args.meta.as_deref(),
        picker_opt.as_ref(),
        storage_opt.as_ref(),
        uploaded_total,
        &args.download_dir,
        added_at_unix,
        &trackers,
        args.max_download_kbps,
        args.max_upload_kbps,
        args.ratio_limit,
        args.seeding_time_limit_mins,
        args.seeded_seconds,
        args.super_seeding,
        &args.category,
        &args.tags,
    );
    let snapshot = Arc::new(RwLock::new(init_details));
    let snapshot_actor = Arc::clone(&snapshot);

    let (cmd_tx, mut cmd_rx) = mpsc::channel::<SessionCommand>(256);
    let (ev_tx, mut ev_rx) = mpsc::channel::<InternalEvent>(2048);

    // Bridge external SessionCommand into InternalEvent
    let ev_cmd_tx = ev_tx.clone();
    tokio::spawn(async move {
        while let Some(cmd) = cmd_rx.recv().await {
            if ev_cmd_tx.send(InternalEvent::Cmd(cmd)).await.is_err() {
                break;
            }
        }
    });

    let id_actor = id.clone();
    let initial_selected = args.selected_files.clone();
    let initial_priorities = args.file_priorities.clone();
    let initial_sequential = args.sequential;
    let lpd_actor = args.lpd.clone();
    let utp_actor = args.utp.clone();
    let torrents_cache_dir = args.torrents_cache_dir.clone();
    let mut ip_filter_actor = Arc::clone(&args.ip_filter);
    let banned_ips_actor = Arc::clone(&args.banned_ips);
    let local_limiter = Arc::new(SharedBandwidthLimiter::new(
        args.max_download_kbps,
        args.max_upload_kbps,
    ));

    tokio::spawn(async move {
        let mut config = args.config;
        let mut meta_opt = args.meta;
        let mut name = initial_name;
        let mut download_dir = args.download_dir;
        let mut state = initial_state;
        let mut user_paused = args.initial_paused;
        let mut queued = args.initial_queued;
        let mut killswitch_active = args.initial_killswitch;
        let mut bound_ip = args.initial_bound_ip;
        let mut max_dl_kbps = args.max_download_kbps;
        let mut max_ul_kbps = args.max_upload_kbps;
        let mut ratio_limit = args.ratio_limit;
        let mut seeding_time_limit_mins = args.seeding_time_limit_mins;
        let mut seeded_seconds = args.seeded_seconds;
        let mut seeded_half_ticks: u8 = 0;
        let mut super_seeding = args.super_seeding;
        let mut category = args.category;
        let mut tags = args.tags;

        let mut meta_collector = MetadataCollector::new();
        let mut pending_selected = initial_selected;
        let mut pending_priorities = initial_priorities;
        let mut pending_sequential = initial_sequential;
        let mut cached_files: Vec<FileDetail> = snapshot_actor
            .read()
            .map(|d| d.files.clone())
            .unwrap_or_default();
        let mut cached_files_completed: isize = picker_opt
            .as_ref()
            .map(|pk| pk.completed_pieces() as isize)
            .unwrap_or(-1);

        let mut next_peer_uid: u64 = 1;
        let mut peers: HashMap<u64, PeerState> = HashMap::new();
        let mut peer_uid_to_ip: HashMap<u64, IpAddr> = HashMap::new();
        let mut bad_piece_strikes: HashMap<IpAddr, u32> = HashMap::new();
        let mut super_seed_assigned: HashMap<u32, u64> = HashMap::new();
        let mut connecting_addrs: HashSet<SocketAddr> = HashSet::new();
        let mut active_addrs: HashSet<SocketAddr> = HashSet::new();
        let mut candidate_queue: VecDeque<(SocketAddr, String)> = VecDeque::new();
        let mut pex_advertised: HashSet<SocketAddr> = HashSet::new();
        let mut tracker_next_announce: HashMap<String, Instant> = HashMap::new();
        let mut tracker_failures: HashMap<String, u32> = HashMap::new();
        let mut last_dht_announce: Option<Instant> = None;
        let mut last_lpd_announce: Option<Instant> = None;
        let mut optimistic_tick: u32 = 0;
        let mut optimistic_cursor: usize = 0;
        let mut optimistic_uids: Vec<u64> = Vec::new();

        for p in initial_peers {
            let ip_banned = banned_ips_actor.read().map(|b| b.contains(&p.ip())).unwrap_or(false);
            if !ip_banned && !(config.enable_ip_filter && ip_filter_actor.is_blocked(p.ip())) {
                candidate_queue.push_back((p, "magnet".to_string()));
            }
        }

        let mut tracker_statuses: Vec<TrackerDetail> = trackers
            .iter()
            .map(|u| TrackerDetail {
                url: u.clone(),
                kind: if u.starts_with("udp://") {
                    "UDP".into()
                } else {
                    "HTTP/HTTPS".into()
                },
                status: if initial_state == TorrentState::Paused {
                    "Wstrzymano".into()
                } else if initial_state == TorrentState::Queued {
                    "W kolejce".into()
                } else {
                    "Oczekiwanie".into()
                },
                peers_found: 0,
                seeders: 0,
                leechers: 0,
                completed_downloads: 0,
            })
            .collect();
        let web_seed_urls = web_seeds;
        let mut webseed_in_flight: usize = 0;

        let mut speed_history: VecDeque<SpeedPoint> = VecDeque::with_capacity(60);
        for i in (0..30).rev() {
            speed_history.push_back(SpeedPoint {
                timestamp_ms: unix_ms().saturating_sub(i * 500),
                download_bps: 0,
                upload_bps: 0,
            });
        }

        let mut dl_bytes_tick: u64 = 0;
        let mut ul_bytes_tick: u64 = 0;
        let mut peak_dl_bps: u64 = 0;
        let mut last_inst_dl_bps: u64 = 0;
        let mut last_inst_ul_bps: u64 = 0;
        let mut last_dht_nodes: usize = 0;
        let mut error_message: Option<String> = None;

        let mut tick_500ms = tokio::time::interval(Duration::from_millis(500));
        let mut tick_maint = tokio::time::interval(Duration::from_secs(2));
        let mut tick_disc = tokio::time::interval(Duration::from_secs(15));

        if is_network_active(state, killswitch_active) {
            dial_candidates(
                64,
                state,
                killswitch_active,
                bound_ip,
                &config,
                info_hash,
                args.peer_id,
                &utp_actor,
                &ev_tx,
                &args.limiter,
                &local_limiter,
                &peers,
                &banned_ips_actor,
                &mut next_peer_uid,
                &mut connecting_addrs,
                &mut active_addrs,
                &mut candidate_queue,
            );
            trigger_discovery(
                info_hash,
                args.peer_id,
                config.listen_port,
                uploaded_total,
                picker_opt.as_ref(),
                meta_opt.as_deref(),
                &tracker_statuses,
                None,
                &args.tracker_client,
                read_opt(&args.dht).as_ref(),
                config.enable_dht,
                bound_ip,
                AnnounceEvent::Started,
                &ev_tx,
            );
            last_dht_announce = Some(Instant::now());
        }

        macro_rules! sync_snapshot {
            () => {{
                if let (Some(ref m), Some(ref st), Some(ref pk)) =
                    (&meta_opt, &storage_opt, &picker_opt)
                {
                    let completed_now = pk.completed_pieces() as isize;
                    if completed_now != cached_files_completed
                        || cached_files.len() != m.files.len()
                        || cached_files
                            .iter()
                            .zip(pk.file_priorities())
                            .any(|(f, &pr)| f.priority != pr)
                    {
                        cached_files = compute_file_details(m, st, pk);
                        cached_files_completed = completed_now;
                    }
                }
                let updated = build_live_details(
                    &id_actor,
                    info_hash,
                    &name,
                    state,
                    meta_opt.as_deref(),
                    picker_opt.as_ref(),
                    storage_opt.as_ref(),
                    &cached_files,
                    uploaded_total,
                    last_inst_dl_bps,
                    last_inst_ul_bps,
                    peak_dl_bps,
                    &peers,
                    &tracker_statuses,
                    &speed_history,
                    &download_dir,
                    added_at_unix,
                    error_message.clone(),
                    last_dht_nodes,
                    max_dl_kbps,
                    max_ul_kbps,
                    ratio_limit,
                    seeding_time_limit_mins,
                    seeded_seconds,
                    super_seeding,
                    &category,
                    &tags,
                );
                if let Ok(mut guard) = snapshot_actor.write() {
                    *guard = updated;
                }
            }};
        }

        loop {
            tokio::select! {
                Some(ev) = ev_rx.recv() => {
                    match ev {
                        InternalEvent::Cmd(cmd) => {
                            match cmd {
                            SessionCommand::Pause => {
                                user_paused = true;
                                state = TorrentState::Paused;
                                disconnect_all_peers(
                                    &mut peers,
                                    &mut connecting_addrs,
                                    &mut active_addrs,
                                    &mut peer_uid_to_ip,
                                    &mut super_seed_assigned,
                                    picker_opt.as_mut(),
                                );
                                if let (Some(ref st), Some(ref pk)) = (&storage_opt, &picker_opt) {
                                    let _ = st.flush().await;
                                    let _ = st.save_fast_resume(pk.bitfield(), uploaded_total).await;
                                }
                            }
                            SessionCommand::Resume => {
                                user_paused = false;
                                if matches!(
                                    state,
                                    TorrentState::Paused | TorrentState::Error | TorrentState::Queued
                                ) {
                                    error_message = None;
                                    queued = false;
                                    let _ = tokio::fs::create_dir_all(&download_dir).await;
                                    state = active_state_for_picker(picker_opt.as_ref());
                                    if is_network_active(state, killswitch_active) {
                                        dial_candidates(
                                            64,
                                            state,
                                            killswitch_active,
                                            bound_ip,
                                            &config,
                                            info_hash,
                                            args.peer_id,
                                            &utp_actor,
                                            &ev_tx,
                                            &args.limiter,
                                            &local_limiter,
                                            &peers,
                                            &banned_ips_actor,
                                            &mut next_peer_uid,
                                            &mut connecting_addrs,
                                            &mut active_addrs,
                                            &mut candidate_queue,
                                        );
                                        trigger_discovery(
                                            info_hash,
                                            args.peer_id,
                                            config.listen_port,
                                            uploaded_total,
                                            picker_opt.as_ref(),
                                            meta_opt.as_deref(),
                                            &tracker_statuses,
                                            None,
                                            &args.tracker_client,
                                            read_opt(&args.dht).as_ref(),
                                            config.enable_dht,
                                            bound_ip,
                                            AnnounceEvent::Started,
                                            &ev_tx,
                                        );
                                        last_dht_announce = Some(Instant::now());
                                    }
                                }
                            }
                            SessionCommand::SetQueued(want_queued) => {
                                queued = want_queued;
                                if !(user_paused
                                    || matches!(state, TorrentState::Error | TorrentState::Checking))
                                {
                                    if want_queued {
                                        if state != TorrentState::Queued {
                                            state = TorrentState::Queued;
                                            disconnect_all_peers(
                                                &mut peers,
                                                &mut connecting_addrs,
                                                &mut active_addrs,
                                                &mut peer_uid_to_ip,
                                                &mut super_seed_assigned,
                                                picker_opt.as_mut(),
                                            );
                                        }
                                    } else if state == TorrentState::Queued {
                                        state = active_state_for_picker(picker_opt.as_ref());
                                        if is_network_active(state, killswitch_active) {
                                            dial_candidates(
                                                64,
                                                state,
                                                killswitch_active,
                                                bound_ip,
                                                &config,
                                                info_hash,
                                                args.peer_id,
                                                &utp_actor,
                                                &ev_tx,
                                                &args.limiter,
                                                &local_limiter,
                                                &peers,
                                                &banned_ips_actor,
                                                &mut next_peer_uid,
                                                &mut connecting_addrs,
                                                &mut active_addrs,
                                                &mut candidate_queue,
                                            );
                                            trigger_discovery(
                                                info_hash,
                                                args.peer_id,
                                                config.listen_port,
                                                uploaded_total,
                                                picker_opt.as_ref(),
                                                meta_opt.as_deref(),
                                                &tracker_statuses,
                                                None,
                                                &args.tracker_client,
                                                read_opt(&args.dht).as_ref(),
                                                config.enable_dht,
                                                bound_ip,
                                                AnnounceEvent::Started,
                                                &ev_tx,
                                            );
                                            last_dht_announce = Some(Instant::now());
                                        }
                                    }
                                }
                            }
                            SessionCommand::Stop { delete_files } => {
                                peers.clear();
                                connecting_addrs.clear();
                                if let Some(ref st) = storage_opt {
                                    let _ = st.flush().await;
                                    if !delete_files {
                                        if let Some(ref pk) = picker_opt {
                                            let _ = st.save_fast_resume(pk.bitfield(), uploaded_total).await;
                                        }
                                    } else {
                                        st.remove_resume_file().await;
                                        st.close_handles();
                                    }
                                }
                                if delete_files {
                                    if let Some(ref meta) = meta_opt {
                                        for f in &meta.files {
                                            let p = download_dir.join(&f.path);
                                            let _ = tokio::fs::remove_file(p).await;
                                        }
                                        if meta.is_multi_file && !meta.name.is_empty() {
                                            let _ = tokio::fs::remove_dir(download_dir.join(&meta.name)).await;
                                        }
                                    }
                                }
                                break;
                            }
                            SessionCommand::AddIncomingPeer { stream, addr, remote_hs, source } => {
                                let ip_banned = banned_ips_actor
                                    .read()
                                    .map(|b| b.contains(&addr.ip()))
                                    .unwrap_or(false);
                                if is_network_active(state, killswitch_active)
                                    && remote_hs.peer_id != args.peer_id
                                    && peers.len() < config.max_peers_per_torrent
                                    && !active_addrs.contains(&addr)
                                    && !ip_banned
                                    && !(config.enable_ip_filter && ip_filter_actor.is_blocked(addr.ip()))
                                {
                                    let uid = next_peer_uid;
                                    next_peer_uid += 1;
                                    active_addrs.insert(addr);
                                    connecting_addrs.insert(addr);
                                    spawn_inbound_peer_task(
                                        uid,
                                        stream,
                                        addr,
                                        source,
                                        remote_hs,
                                        info_hash,
                                        args.peer_id,
                                        ev_tx.clone(),
                                        Arc::clone(&args.limiter),
                                        Arc::clone(&local_limiter),
                                    );
                                }
                            }
                            SessionCommand::InjectPeers { peers: new_peers, source } => {
                                let guard_banned = banned_ips_actor.read().ok();
                                for addr in new_peers {
                                    let is_self_port = addr.ip().is_loopback()
                                        && addr.port() == config.listen_port;
                                    let is_banned = guard_banned
                                        .as_ref()
                                        .map(|b| b.contains(&addr.ip()))
                                        .unwrap_or(false);
                                    if !is_self_port
                                        && !is_banned
                                        && !active_addrs.contains(&addr)
                                        && !(config.enable_ip_filter && ip_filter_actor.is_blocked(addr.ip()))
                                        && candidate_queue.len() < 4000
                                    {
                                        candidate_queue.push_back((addr, source.clone()));
                                    }
                                }
                                drop(guard_banned);
                                dial_candidates(
                                    64,
                                    state,
                                    killswitch_active,
                                    bound_ip,
                                    &config,
                                    info_hash,
                                    args.peer_id,
                                    &utp_actor,
                                    &ev_tx,
                                    &args.limiter,
                                    &local_limiter,
                                    &peers,
                                    &banned_ips_actor,
                                    &mut next_peer_uid,
                                    &mut connecting_addrs,
                                    &mut active_addrs,
                                    &mut candidate_queue,
                                );
                            }
                            SessionCommand::UpdateConfig(new_cfg) => {
                                let cache_bytes = new_cfg.write_cache_mb.saturating_mul(1024 * 1024);
                                config = new_cfg;
                                if let Some(ref st) = storage_opt {
                                    st.set_cache_budget_bytes(cache_bytes);
                                }
                            }
                            SessionCommand::SetKillSwitch { active, bound_ip: next_ip } => {
                                let changed = killswitch_active != active || bound_ip != next_ip;
                                killswitch_active = active;
                                bound_ip = next_ip;
                                if active && changed {
                                    disconnect_all_peers(
                                        &mut peers,
                                        &mut connecting_addrs,
                                        &mut active_addrs,
                                        &mut peer_uid_to_ip,
                                        &mut super_seed_assigned,
                                        picker_opt.as_mut(),
                                    );
                                }
                            }
                            SessionCommand::UpdateOptions(opts) => {
                                if let Some(seq) = opts.sequential {
                                    pending_sequential = seq;
                                    if let Some(ref mut pk) = picker_opt {
                                        pk.set_sequential(seq);
                                    }
                                }
                                if let Some(prios) = opts.file_priorities {
                                    pending_priorities = Some(prios.clone());
                                    if let Some(ref mut pk) = picker_opt {
                                        pk.set_file_priorities(&prios);
                                        cached_files_completed = -1;
                                        if pk.is_complete() && state == TorrentState::Downloading {
                                            state = TorrentState::Seeding;
                                        } else if !pk.is_complete() && state == TorrentState::Seeding {
                                            state = TorrentState::Downloading;
                                        }
                                        refill_all_peers(&mut peers, Some(pk));
                                    }
                                } else if let Some(sel) = opts.selected_files {
                                    pending_selected = Some(sel.clone());
                                    if let Some(ref mut pk) = picker_opt {
                                        pk.set_selected_files(&sel);
                                        cached_files_completed = -1;
                                        if pk.is_complete() && state == TorrentState::Downloading {
                                            state = TorrentState::Seeding;
                                        } else if !pk.is_complete() && state == TorrentState::Seeding {
                                            state = TorrentState::Downloading;
                                        }
                                        refill_all_peers(&mut peers, Some(pk));
                                    }
                                }
                                if let Some(dl_k) = opts.max_download_kbps {
                                    max_dl_kbps = dl_k;
                                    local_limiter.update_limits(max_dl_kbps, max_ul_kbps);
                                }
                                if let Some(ul_k) = opts.max_upload_kbps {
                                    max_ul_kbps = ul_k;
                                    local_limiter.update_limits(max_dl_kbps, max_ul_kbps);
                                }
                                if let Some(r) = opts.ratio_limit {
                                    ratio_limit = if r > 0.0 { Some(r) } else { None };
                                }
                                if let Some(m) = opts.seeding_time_limit_mins {
                                    seeding_time_limit_mins = if m > 0 { Some(m) } else { None };
                                }
                                if let Some(ss) = opts.super_seeding {
                                    super_seeding = ss;
                                    super_seed_assigned.clear();
                                    for p in peers.values_mut() {
                                        p.super_seed_offered_piece = None;
                                    }
                                }
                                if let Some(cat) = opts.category {
                                    category = cat;
                                }
                                if let Some(tgs) = opts.tags {
                                    tags = tgs;
                                }
                            }
                            SessionCommand::UpdateIpFilter(new_filter) => {
                                ip_filter_actor = new_filter;
                                if config.enable_ip_filter {
                                    let blocked_uids: Vec<u64> = peers
                                        .iter()
                                        .filter(|(_, p)| ip_filter_actor.is_blocked(p.addr.ip()))
                                        .map(|(&u, _)| u)
                                        .collect();
                                    for uid in blocked_uids {
                                        if let Some(removed) = peers.remove(&uid) {
                                            active_addrs.remove(&removed.addr);
                                            peer_uid_to_ip.remove(&uid);
                                            if let Some(ref mut pk) = picker_opt {
                                                pk.remove_peer_bitfield(&removed.bitfield, uid);
                                            }
                                        }
                                    }
                                }
                            }
                            SessionCommand::Reannounce => {
                                if is_network_active(state, killswitch_active) {
                                    tracker_next_announce.clear();
                                    trigger_discovery(
                                        info_hash,
                                        args.peer_id,
                                        config.listen_port,
                                        uploaded_total,
                                        picker_opt.as_ref(),
                                        meta_opt.as_deref(),
                                        &tracker_statuses,
                                        None,
                                        &args.tracker_client,
                                        read_opt(&args.dht).as_ref(),
                                        config.enable_dht,
                                        bound_ip,
                                        AnnounceEvent::None,
                                        &ev_tx,
                                    );
                                    last_dht_announce = Some(Instant::now());
                                    dial_candidates(
                                        64,
                                        state,
                                        killswitch_active,
                                        bound_ip,
                                        &config,
                                        info_hash,
                                        args.peer_id,
                                        &utp_actor,
                                        &ev_tx,
                                        &args.limiter,
                                        &local_limiter,
                                        &peers,
                                        &banned_ips_actor,
                                        &mut next_peer_uid,
                                        &mut connecting_addrs,
                                        &mut active_addrs,
                                        &mut candidate_queue,
                                    );
                                }
                            }
                            SessionCommand::AddTracker(raw_url) => {
                                let trimmed = raw_url.trim().to_string();
                                if !trimmed.is_empty()
                                    && !tracker_statuses.iter().any(|t| t.url.eq_ignore_ascii_case(&trimmed))
                                {
                                    let new_tr = TrackerDetail {
                                        url: trimmed.clone(),
                                        kind: if trimmed.starts_with("udp://") {
                                            "UDP".into()
                                        } else {
                                            "HTTP/HTTPS".into()
                                        },
                                        status: "Oczekiwanie".into(),
                                        peers_found: 0,
                                        seeders: 0,
                                        leechers: 0,
                                        completed_downloads: 0,
                                    };
                                    tracker_next_announce.remove(&trimmed);
                                    tracker_statuses.push(new_tr);
                                    if is_network_active(state, killswitch_active) {
                                        trigger_discovery(
                                            info_hash,
                                            args.peer_id,
                                            config.listen_port,
                                            uploaded_total,
                                            picker_opt.as_ref(),
                                            meta_opt.as_deref(),
                                            std::slice::from_ref(&tracker_statuses[tracker_statuses.len() - 1]),
                                            None,
                                            &args.tracker_client,
                                            None,
                                            false,
                                            bound_ip,
                                            AnnounceEvent::Started,
                                            &ev_tx,
                                        );
                                    }
                                }
                            }
                            SessionCommand::ForceRecheck => {
                                if let Some(ref st) = storage_opt {
                                    state = TorrentState::Checking;
                                    error_message = None;
                                    disconnect_all_peers(
                                        &mut peers,
                                        &mut connecting_addrs,
                                        &mut active_addrs,
                                        &mut peer_uid_to_ip,
                                        &mut super_seed_assigned,
                                        picker_opt.as_mut(),
                                    );
                                    let st_c = st.clone();
                                    let tx_r = ev_tx.clone();
                                    let up_snap = uploaded_total;
                                    tokio::spawn(async move {
                                        let res = st_c
                                            .recheck_all_with_uploaded(up_snap)
                                            .await
                                            .map_err(|e| e.to_string());
                                        let _ = tx_r.send(InternalEvent::RecheckDone(res)).await;
                                    });
                                }
                            }
                            SessionCommand::MoveStorage { new_dir, reply } => {
                                if let Some(ref st) = storage_opt {
                                    disconnect_all_peers(
                                        &mut peers,
                                        &mut connecting_addrs,
                                        &mut active_addrs,
                                        &mut peer_uid_to_ip,
                                        &mut super_seed_assigned,
                                        picker_opt.as_mut(),
                                    );
                                    match st.move_to_dir(new_dir.clone(), config.preallocate_files).await {
                                        Ok(moved_st) => {
                                            download_dir = new_dir;
                                            storage_opt = Some(moved_st);
                                            if let (Some(ref s), Some(ref pk)) = (&storage_opt, &picker_opt) {
                                                let _ = s.save_fast_resume(pk.bitfield(), uploaded_total).await;
                                            }
                                            crate::logs::push_log(
                                                "INFO",
                                                "storage",
                                                format!("Przeniesiono pliki torrenta „{name}” do {}", download_dir.display()),
                                            );
                                            sync_snapshot!();
                                            let _ = reply.send(Ok(()));
                                        }
                                        Err(e) => {
                                            let msg = match e {
                                                StorageError::Io(ref io_e) => format_disk_error_pl(io_e),
                                                other => other.to_string(),
                                            };
                                            let _ = reply.send(Err(msg));
                                        }
                                    }
                                } else {
                                    download_dir = new_dir;
                                    sync_snapshot!();
                                    let _ = reply.send(Ok(()));
                                }
                            }
                            }
                            sync_snapshot!();
                        }

                        InternalEvent::RecheckDone(res) => {
                            match res {
                                Ok(new_bf) => {
                                    if let Some(ref mut pk) = picker_opt {
                                        pk.set_have_bitfield(new_bf);
                                        cached_files_completed = -1;
                                    }
                                    state = if user_paused {
                                        TorrentState::Paused
                                    } else if queued {
                                        TorrentState::Queued
                                    } else {
                                        active_state_for_picker(picker_opt.as_ref())
                                    };
                                    crate::logs::push_log(
                                        "INFO",
                                        "engine",
                                        format!("Zakończono sprawdzanie plików: „{name}”"),
                                    );
                                    if is_network_active(state, killswitch_active) {
                                        dial_candidates(
                                            64,
                                            state,
                                            killswitch_active,
                                            bound_ip,
                                            &config,
                                            info_hash,
                                            args.peer_id,
                                            &utp_actor,
                                            &ev_tx,
                                            &args.limiter,
                                            &local_limiter,
                                            &peers,
                                            &banned_ips_actor,
                                            &mut next_peer_uid,
                                            &mut connecting_addrs,
                                            &mut active_addrs,
                                            &mut candidate_queue,
                                        );
                                    }
                                }
                                Err(err_msg) => {
                                    state = TorrentState::Error;
                                    error_message = Some(err_msg);
                                }
                            }
                            sync_snapshot!();
                        }

                        InternalEvent::PeerHandshakeOk { uid, addr, source, remote_hs, tx } => {
                            connecting_addrs.remove(&addr);
                            let ip_banned = banned_ips_actor
                                .read()
                                .map(|b| b.contains(&addr.ip()))
                                .unwrap_or(false);
                            if !is_network_active(state, killswitch_active)
                                || remote_hs.peer_id == args.peer_id
                                || ip_banned
                                || peers.len() >= config.max_peers_per_torrent
                            {
                                active_addrs.remove(&addr);
                                continue;
                            }
                            let num_pieces = meta_opt.as_ref().map(|m| m.num_pieces()).unwrap_or(0);
                            peer_uid_to_ip.insert(uid, addr.ip());
                            let peer_state = PeerState {
                                uid,
                                addr,
                                source,
                                client_name: peer_id_to_client(&remote_hs.peer_id),
                                tx: tx.clone(),
                                bitfield: BitField::new_empty(num_pieces),
                                sent_have_all: false,
                                raw_wire_bitfield: None,
                                pending_haves: Vec::new(),
                                peer_choking: true,
                                am_interested: false,
                                am_choking: false, // Start unchoked for fast swarm reciprocation
                                peer_interested: false,
                                supports_fast: remote_hs.supports_fast(),
                                peer_ut_metadata: None,
                                peer_ut_pex: None,
                                in_flight: HashMap::new(),
                                allowed_fast_set: HashSet::new(),
                                pipeline: AdaptivePipeline::new(),
                                connected_at: Instant::now(),
                                last_block_at: Instant::now(),
                                snubbed: false,
                                dl_bytes_window: 0,
                                ul_bytes_window: 0,
                                dl_bps: 0,
                                ul_bps: 0,
                                super_seed_offered_piece: None,
                                super_seed_offered_at: Instant::now(),
                            };
                            peers.insert(uid, peer_state);

                            // 1. Send BEP 10 Extended Handshake
                            if remote_hs.supports_extensions() {
                                let meta_sz = meta_opt.as_ref().map(|m| m.raw_info.len());
                                let ext_hs = ExtendedHandshake::local_default(meta_sz, config.listen_port);
                                let _ = tx.try_send(PeerMessage::Extended {
                                    ext_id: 0,
                                    payload: ext_hs.encode(),
                                });
                            }

                            // 2. Send our Bitfield / HaveAll / HaveNone (BEP 16 Super-Seeding advertises empty first!)
                            if let Some(ref pk) = picker_opt {
                                if super_seeding && pk.is_complete() {
                                    if remote_hs.supports_fast() {
                                        let _ = tx.try_send(PeerMessage::HaveNone);
                                    }
                                    if let Some(p_idx) = pick_super_seed_piece(
                                        pk,
                                        &peers[&uid].bitfield,
                                        &super_seed_assigned,
                                        &peers,
                                    ) {
                                        super_seed_assigned.insert(p_idx, uid);
                                        if let Some(ps) = peers.get_mut(&uid) {
                                            ps.super_seed_offered_piece = Some(p_idx);
                                            ps.super_seed_offered_at = Instant::now();
                                        }
                                        let _ = tx.try_send(PeerMessage::Have(p_idx));
                                    }
                                } else if pk.is_complete() && remote_hs.supports_fast() {
                                    let _ = tx.try_send(PeerMessage::HaveAll);
                                } else if pk.completed_pieces() == 0 && remote_hs.supports_fast() {
                                    let _ = tx.try_send(PeerMessage::HaveNone);
                                } else if pk.completed_pieces() > 0 {
                                    let _ = tx.try_send(PeerMessage::Bitfield(
                                        Bytes::copy_from_slice(pk.bitfield().as_bytes()),
                                    ));
                                }
                            }
                            let _ = tx.try_send(PeerMessage::Unchoke);
                        }

                        InternalEvent::PeerWire { uid, msg } => {
                            let q_before = candidate_queue.len();
                            handle_peer_message(
                                uid,
                                msg,
                                &mut state,
                                &mut name,
                                info_hash,
                                &download_dir,
                                &config,
                                super_seeding,
                                &mut super_seed_assigned,
                                &mut meta_opt,
                                &mut storage_opt,
                                &mut picker_opt,
                                pending_selected.as_deref(),
                                pending_priorities.as_deref(),
                                pending_sequential,
                                &mut meta_collector,
                                &mut peers,
                                &mut candidate_queue,
                                &active_addrs,
                                &ip_filter_actor,
                                &banned_ips_actor,
                                &torrents_cache_dir,
                                &mut cached_files_completed,
                                &tracker_statuses,
                                &web_seed_urls,
                                &mut dl_bytes_tick,
                                &read_opt(&args.dht),
                                &ev_tx,
                                &args.limiter,
                                &local_limiter,
                            ).await;
                            if candidate_queue.len() > q_before {
                                dial_candidates(
                                    32,
                                    state,
                                    killswitch_active,
                                    bound_ip,
                                    &config,
                                    info_hash,
                                    args.peer_id,
                                    &utp_actor,
                                    &ev_tx,
                                    &args.limiter,
                                    &local_limiter,
                                    &peers,
                                    &banned_ips_actor,
                                    &mut next_peer_uid,
                                    &mut connecting_addrs,
                                    &mut active_addrs,
                                    &mut candidate_queue,
                                );
                            }
                        }

                        InternalEvent::PeerClosed { uid, addr } => {
                            connecting_addrs.remove(&addr);
                            peer_uid_to_ip.remove(&uid);
                            super_seed_assigned.retain(|_, owner| *owner != uid);
                            if let Some(removed) = peers.remove(&uid) {
                                active_addrs.remove(&removed.addr);
                                if let Some(ref mut pk) = picker_opt {
                                    pk.remove_peer_bitfield(&removed.bitfield, uid);
                                }
                            } else {
                                active_addrs.remove(&addr);
                            }
                        }

                        InternalEvent::PieceVerified { piece, valid, contributors, disk_error } => {
                            let mut finished_now = false;
                            if let Some(err_msg) = disk_error {
                                if let Some(ref mut pk) = picker_opt {
                                    pk.complete_verification(piece, false);
                                }
                                state = TorrentState::Error;
                                error_message = Some(err_msg.clone());
                                crate::logs::push_log(
                                    "ERROR",
                                    "storage",
                                    format!("Błąd zapisu „{name}”: {err_msg}"),
                                );
                                disconnect_all_peers(
                                    &mut peers,
                                    &mut connecting_addrs,
                                    &mut active_addrs,
                                    &mut peer_uid_to_ip,
                                    &mut super_seed_assigned,
                                    picker_opt.as_mut(),
                                );
                                continue;
                            }

                            if let Some(ref mut pk) = picker_opt {
                                pk.complete_verification(piece, valid);
                                if valid {
                                    for p in peers.values() {
                                        if !p.bitfield.has(piece as usize) {
                                            let _ = p.tx.try_send(PeerMessage::Have(piece));
                                        }
                                    }
                                    if pk.is_complete() && state == TorrentState::Downloading {
                                        state = TorrentState::Seeding;
                                        finished_now = true;
                                    }
                                } else {
                                    // Swarm security: strike contributors of corrupt piece; ban IP at 2 strikes
                                    let mut ips_hit = HashSet::new();
                                    for c_uid in contributors {
                                        if let Some(&ip) = peer_uid_to_ip.get(&c_uid) {
                                            ips_hit.insert(ip);
                                        }
                                    }
                                    for ip in ips_hit {
                                        let strikes = bad_piece_strikes.entry(ip).or_insert(0);
                                        *strikes = strikes.saturating_add(1);
                                        if *strikes >= 2 {
                                            if let Ok(mut b) = banned_ips_actor.write() {
                                                b.insert(ip);
                                            }
                                            crate::logs::push_log(
                                                "WARN",
                                                "security",
                                                format!(
                                                    "Zbanowano adres IP {ip} po {strikes} błędnych kawałkach (hash fail)"
                                                ),
                                            );
                                            let bad_uids: Vec<u64> = peers
                                                .iter()
                                                .filter(|(_, p)| p.addr.ip() == ip)
                                                .map(|(&u, _)| u)
                                                .collect();
                                            for buid in bad_uids {
                                                if let Some(rem) = peers.remove(&buid) {
                                                    active_addrs.remove(&rem.addr);
                                                    peer_uid_to_ip.remove(&buid);
                                                    pk.remove_peer_bitfield(&rem.bitfield, buid);
                                                }
                                            }
                                            candidate_queue.retain(|(a, _)| a.ip() != ip);
                                        }
                                    }
                                }
                            }
                            if finished_now {
                                crate::logs::push_log(
                                    "INFO",
                                    "engine",
                                    format!("Pobieranie zakończone: „{name}”"),
                                );
                                if let (Some(ref st), Some(ref pk)) = (&storage_opt, &picker_opt) {
                                    let _ = st.flush().await;
                                    let _ = st.save_fast_resume(pk.bitfield(), uploaded_total).await;
                                }
                                trigger_discovery(
                                    info_hash,
                                    args.peer_id,
                                    config.listen_port,
                                    uploaded_total,
                                    picker_opt.as_ref(),
                                    meta_opt.as_deref(),
                                    &tracker_statuses,
                                    None,
                                    &args.tracker_client,
                                    None,
                                    false,
                                    bound_ip,
                                    AnnounceEvent::Completed,
                                    &ev_tx,
                                );
                            } else if !valid {
                                // Immediately re-request blocks for failed piece from fast peers
                                refill_all_peers(&mut peers, picker_opt.as_mut());
                            }
                        }

                        InternalEvent::WebSeedPiece { piece, result } => {
                            webseed_in_flight = webseed_in_flight.saturating_sub(1);
                            match result {
                                Ok(bytes) => {
                                    dl_bytes_tick += bytes.len() as u64;
                                    if let Some(ref st) = storage_opt {
                                        let st_clone = st.clone();
                                        let tx_v = ev_tx.clone();
                                        tokio::spawn(async move {
                                            let (valid, disk_error) = match st_clone.verify_and_store_piece(piece, bytes).await {
                                                Ok(()) => (true, None),
                                                Err(StorageError::HashMismatch(_)) => (false, None),
                                                Err(StorageError::Io(e)) => (false, Some(format_disk_error_pl(&e))),
                                                Err(e) => (false, Some(e.to_string())),
                                            };
                                            let _ = tx_v.send(InternalEvent::PieceVerified {
                                                piece,
                                                valid,
                                                contributors: Vec::new(),
                                                disk_error,
                                            }).await;
                                        });
                                    }
                                }
                                Err(_) => {
                                    if let Some(ref mut pk) = picker_opt {
                                        pk.complete_verification(piece, false);
                                    }
                                }
                            }
                            spawn_webseed_jobs(
                                &config,
                                state,
                                killswitch_active,
                                bound_ip,
                                &web_seed_urls,
                                &mut webseed_in_flight,
                                &meta_opt,
                                &mut picker_opt,
                                &args.webseed_client,
                                &args.limiter,
                                &local_limiter,
                                &ev_tx,
                            );
                        }

                        InternalEvent::BlockUploaded { uid, bytes } => {
                            uploaded_total += bytes as u64;
                            ul_bytes_tick += bytes as u64;
                            if let Some(p) = peers.get_mut(&uid) {
                                p.ul_bytes_window += bytes as u64;
                            }
                        }

                        InternalEvent::TrackerResult { url, status, peers: found, seeders, leechers, completed_downloads, interval_secs } => {
                            let now = Instant::now();
                            if let Some(iv) = interval_secs {
                                tracker_failures.remove(&url);
                                tracker_next_announce.insert(
                                    url.clone(),
                                    now + Duration::from_secs(iv.clamp(60, 3600)),
                                );
                            } else {
                                let fails = tracker_failures.entry(url.clone()).or_insert(0);
                                *fails = fails.saturating_add(1);
                                let backoff = 60u64.saturating_mul(1u64 << (*fails).min(4)).min(960);
                                tracker_next_announce
                                    .insert(url.clone(), now + Duration::from_secs(backoff));
                            }
                            if let Some(tr) = tracker_statuses.iter_mut().find(|t| t.url == url) {
                                tr.status = status;
                                tr.peers_found = found.len();
                                tr.seeders = seeders;
                                tr.leechers = leechers;
                                tr.completed_downloads = completed_downloads;
                            }
                            let guard_banned = banned_ips_actor.read().ok();
                            for addr in found {
                                let is_self = addr.ip().is_loopback()
                                    && addr.port() == config.listen_port;
                                let is_banned = guard_banned
                                    .as_ref()
                                    .map(|b| b.contains(&addr.ip()))
                                    .unwrap_or(false);
                                if !is_self
                                    && !is_banned
                                    && !active_addrs.contains(&addr)
                                    && !(config.enable_ip_filter && ip_filter_actor.is_blocked(addr.ip()))
                                    && candidate_queue.len() < 4000
                                {
                                    candidate_queue.push_back((addr, "tracker".to_string()));
                                }
                            }
                            drop(guard_banned);
                            dial_candidates(
                                64,
                                state,
                                killswitch_active,
                                bound_ip,
                                &config,
                                info_hash,
                                args.peer_id,
                                &utp_actor,
                                &ev_tx,
                                &args.limiter,
                                &local_limiter,
                                &peers,
                                &banned_ips_actor,
                                &mut next_peer_uid,
                                &mut connecting_addrs,
                                &mut active_addrs,
                                &mut candidate_queue,
                            );
                        }
                    }
                }

                _ = tick_500ms.tick() => {
                    local_limiter.reset_half_second_budget();

                    // Check asynchronous disk write errors
                    if state != TorrentState::Error {
                        if let Some(disk_err) = storage_opt.as_ref().and_then(TorrentStorage::take_disk_error) {
                            state = TorrentState::Error;
                            error_message = Some(disk_err.clone());
                            crate::logs::push_log(
                                "ERROR",
                                "storage",
                                format!("Błąd dysku „{name}”: {disk_err}"),
                            );
                            disconnect_all_peers(
                                &mut peers,
                                &mut connecting_addrs,
                                &mut active_addrs,
                                &mut peer_uid_to_ip,
                                &mut super_seed_assigned,
                                picker_opt.as_mut(),
                            );
                        }
                    }

                    let inst_dl_bps = dl_bytes_tick * 2;
                    let inst_ul_bps = ul_bytes_tick * 2;
                    dl_bytes_tick = 0;
                    ul_bytes_tick = 0;
                    if inst_dl_bps > peak_dl_bps {
                        peak_dl_bps = inst_dl_bps;
                    }

                    for p in peers.values_mut() {
                        p.dl_bps = p.dl_bytes_window * 2;
                        p.ul_bps = p.ul_bytes_window * 2;
                        p.dl_bytes_window = 0;
                        p.ul_bytes_window = 0;
                    }

                    if speed_history.len() >= 60 {
                        speed_history.pop_front();
                    }
                    speed_history.push_back(SpeedPoint {
                        timestamp_ms: unix_ms(),
                        download_bps: inst_dl_bps,
                        upload_bps: inst_ul_bps,
                    });

                    // Track seeding time & enforce per-torrent ratio/time auto-stop limits
                    if state == TorrentState::Seeding && !killswitch_active {
                        seeded_half_ticks = seeded_half_ticks.wrapping_add(1);
                        if seeded_half_ticks.is_multiple_of(2) {
                            seeded_seconds = seeded_seconds.saturating_add(1);
                        }
                        let dl_done = picker_opt
                            .as_ref()
                            .map(PiecePicker::verified_bytes)
                            .unwrap_or(0);
                        let cur_ratio = if dl_done > 0 {
                            uploaded_total as f64 / dl_done as f64
                        } else {
                            0.0
                        };
                        let hit_ratio = ratio_limit
                            .map(|lim| lim > 0.0 && dl_done > 0 && cur_ratio >= lim)
                            .unwrap_or(false);
                        let hit_time = seeding_time_limit_mins
                            .map(|mins| mins > 0 && seeded_seconds >= mins.saturating_mul(60))
                            .unwrap_or(false);
                        if hit_ratio || hit_time {
                            user_paused = true;
                            state = TorrentState::Paused;
                            disconnect_all_peers(
                                &mut peers,
                                &mut connecting_addrs,
                                &mut active_addrs,
                                &mut peer_uid_to_ip,
                                &mut super_seed_assigned,
                                picker_opt.as_mut(),
                            );
                            if let (Some(ref st), Some(ref pk)) = (&storage_opt, &picker_opt) {
                                let _ = st.flush().await;
                                let _ = st.save_fast_resume(pk.bitfield(), uploaded_total).await;
                            }
                            crate::logs::push_log(
                                "INFO",
                                "limits",
                                format!("Osiągnięto limit udostępniania (ratio/czas) dla „{name}” — zatrzymano."),
                            );
                        }
                    }

                    // Dial queued candidate peers aggressively & replenish parallel WebSeeds
                    dial_candidates(
                        64,
                        state,
                        killswitch_active,
                        bound_ip,
                        &config,
                        info_hash,
                        args.peer_id,
                        &utp_actor,
                        &ev_tx,
                        &args.limiter,
                        &local_limiter,
                        &peers,
                        &banned_ips_actor,
                        &mut next_peer_uid,
                        &mut connecting_addrs,
                        &mut active_addrs,
                        &mut candidate_queue,
                    );
                    spawn_webseed_jobs(
                        &config,
                        state,
                        killswitch_active,
                        bound_ip,
                        &web_seed_urls,
                        &mut webseed_in_flight,
                        &meta_opt,
                        &mut picker_opt,
                        &args.webseed_client,
                        &args.limiter,
                        &local_limiter,
                        &ev_tx,
                    );

                    // Publish fresh lock-short snapshot
                    let dht_nodes = if let Some(ref d) = read_opt(&args.dht) {
                        d.routing_size().await
                    } else {
                        0
                    };
                    last_inst_dl_bps = inst_dl_bps;
                    last_inst_ul_bps = inst_ul_bps;
                    last_dht_nodes = dht_nodes;
                    sync_snapshot!();
                }

                _ = tick_maint.tick() => {
                    if !is_network_active(state, killswitch_active) {
                        continue;
                    }
                    // Snubbing & Slow-Peer Eviction
                    let mut evict_uids = Vec::new();
                    let now = Instant::now();
                    for (&uid, p) in &mut peers {
                        p.pipeline.decay_idle();
                        if !p.in_flight.is_empty() && now.duration_since(p.last_block_at) > Duration::from_secs(10) {
                            p.snubbed = true;
                            p.pipeline.on_snub_or_choke();
                            p.in_flight.clear();
                            if let Some(ref mut pk) = picker_opt {
                                pk.release_peer_requests(uid);
                            }
                        }
                        if !candidate_queue.is_empty()
                            && now.duration_since(p.connected_at) > Duration::from_secs(25)
                            && p.snubbed
                            && p.dl_bps < 1024
                            && p.ul_bps < 1024
                        {
                            evict_uids.push(uid);
                        }
                    }
                    for uid in evict_uids {
                        super_seed_assigned.retain(|_, owner| *owner != uid);
                        peer_uid_to_ip.remove(&uid);
                        if let Some(removed) = peers.remove(&uid) {
                            active_addrs.remove(&removed.addr);
                            if let Some(ref mut pk) = picker_opt {
                                pk.remove_peer_bitfield(&removed.bitfield, uid);
                            }
                        }
                    }

                    // BEP 16 Super-Seeding: advance stalled single-leecher peer if needed
                    if super_seeding && peers.len() == 1 {
                        if let Some(ref pk) = picker_opt {
                            if pk.is_complete() {
                                let only_uid = *peers.keys().next().unwrap();
                                let offered = peers[&only_uid].super_seed_offered_piece;
                                let need_advance = offered
                                    .map(|op| {
                                        peers[&only_uid].bitfield.has(op as usize)
                                            || peers[&only_uid].super_seed_offered_at.elapsed()
                                                > Duration::from_secs(15)
                                    })
                                    .unwrap_or(true);
                                if need_advance {
                                    if let Some(op) = offered {
                                        super_seed_assigned.remove(&op);
                                    }
                                    if let Some(next_p) = pick_super_seed_piece(
                                        pk,
                                        &peers[&only_uid].bitfield,
                                        &super_seed_assigned,
                                        &peers,
                                    ) {
                                        super_seed_assigned.insert(next_p, only_uid);
                                        if let Some(p) = peers.get_mut(&only_uid) {
                                            p.super_seed_offered_piece = Some(next_p);
                                            p.super_seed_offered_at = Instant::now();
                                            let _ = p.tx.try_send(PeerMessage::Have(next_p));
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // Tit-for-Tat Seeding Choker: top 16 peers + 2 rotating optimistic slots
                    optimistic_tick = optimistic_tick.wrapping_add(1);
                    let mut ranked: Vec<(u64, u64)> = peers
                        .values()
                        .filter(|p| p.peer_interested)
                        .map(|p| {
                            let score = if state == TorrentState::Downloading {
                                p.dl_bps
                            } else {
                                p.ul_bps
                            };
                            (score, p.uid)
                        })
                        .collect();
                    ranked.sort_by_key(|a| std::cmp::Reverse(a.0));
                    let mut allowed_set: HashSet<u64> =
                        ranked.iter().take(16).map(|(_, u)| *u).collect();
                    let tail: Vec<u64> = ranked.iter().skip(16).map(|(_, u)| *u).collect();
                    if !tail.is_empty() {
                        let need_rotate = optimistic_tick.is_multiple_of(20)
                            || optimistic_uids.iter().all(|u| !tail.contains(u));
                        if need_rotate {
                            optimistic_uids.clear();
                            for offset in 0..tail.len().min(2) {
                                let idx = (optimistic_cursor + offset) % tail.len();
                                optimistic_uids.push(tail[idx]);
                            }
                            optimistic_cursor = (optimistic_cursor + 2) % tail.len();
                        }
                        for u in &optimistic_uids {
                            if tail.contains(u) {
                                allowed_set.insert(*u);
                            }
                        }
                    } else {
                        optimistic_uids.clear();
                    }
                    for (&uid, p) in &mut peers {
                        let should_unchoke = allowed_set.contains(&uid) || ranked.len() <= 18;
                        if should_unchoke && p.am_choking {
                            p.am_choking = false;
                            let _ = p.tx.try_send(PeerMessage::Unchoke);
                        } else if !should_unchoke && !p.am_choking {
                            p.am_choking = true;
                            let _ = p.tx.try_send(PeerMessage::Choke);
                        }
                    }

                    // Re-fill request pipelines across active unchoked peers
                    refill_all_peers(&mut peers, picker_opt.as_mut());

                    // Request missing magnet metadata pieces if still FetchingMetadata
                    if state == TorrentState::FetchingMetadata {
                        for p in peers.values() {
                            if let Some(ext_id) = p.peer_ut_metadata {
                                if let Some(piece) = meta_collector.next_missing_piece() {
                                    let req = UtMetadataMsg::Request { piece }.encode();
                                    let _ = p.tx.try_send(PeerMessage::Extended {
                                        ext_id,
                                        payload: req,
                                    });
                                }
                            }
                        }
                    }
                }

                _ = tick_disc.tick() => {
                    if !is_network_active(state, killswitch_active) {
                        continue;
                    }
                    let now = Instant::now();
                    // Delta BEP 11 PEX (added/dropped) across connected peers
                    if config.enable_pex {
                        let current_addrs: HashSet<SocketAddr> =
                            peers.values().map(|p| p.addr).collect();
                        let added: Vec<SocketAddr> = current_addrs
                            .difference(&pex_advertised)
                            .take(32)
                            .copied()
                            .collect();
                        let dropped: Vec<SocketAddr> = pex_advertised
                            .difference(&current_addrs)
                            .take(32)
                            .copied()
                            .collect();
                        if !added.is_empty() || !dropped.is_empty() {
                            for a in &added {
                                pex_advertised.insert(*a);
                            }
                            for d in &dropped {
                                pex_advertised.remove(d);
                            }
                            let pex_payload = UtPexMsg { added, dropped }.encode();
                            for p in peers.values() {
                                if let Some(pex_id) = p.peer_ut_pex {
                                    let _ = p.tx.try_send(PeerMessage::Extended {
                                        ext_id: pex_id,
                                        payload: pex_payload.clone(),
                                    });
                                }
                            }
                        }
                    }

                    // Rate-limited BEP 14 LPD (60s)
                    if config.enable_lpd
                        && last_lpd_announce
                            .is_none_or(|t| now.duration_since(t) >= Duration::from_secs(60))
                    {
                        if let Some(ref lpd) = read_opt(&lpd_actor) {
                            lpd.announce_torrent(info_hash, config.listen_port).await;
                            last_lpd_announce = Some(now);
                        }
                    }

                    // Rate-limited DHT (180s healthy, 45s sparse swarm) & interval-respecting trackers
                    let dht_interval = if peers.len() < 8 {
                        Duration::from_secs(45)
                    } else {
                        Duration::from_secs(180)
                    };
                    let dht_due = config.enable_dht
                        && last_dht_announce.is_none_or(|t| now.duration_since(t) >= dht_interval);
                    if dht_due {
                        last_dht_announce = Some(now);
                    }
                    trigger_discovery(
                        info_hash,
                        args.peer_id,
                        config.listen_port,
                        uploaded_total,
                        picker_opt.as_ref(),
                        meta_opt.as_deref(),
                        &tracker_statuses,
                        Some(&tracker_next_announce),
                        &args.tracker_client,
                        read_opt(&args.dht).as_ref(),
                        dht_due,
                        bound_ip,
                        AnnounceEvent::None,
                        &ev_tx,
                    );

                    // Save periodic fast resume checkpoint
                    if let (Some(ref st), Some(ref pk)) = (&storage_opt, &picker_opt) {
                        let _ = st.save_fast_resume(pk.bitfield(), uploaded_total).await;
                    }
                }
            }
        }
    });

    Ok(TorrentHandle {
        id,
        info_hash,
        cmd_tx,
        snapshot,
    })
}

fn read_opt<T: Clone>(lock: &RwLock<Option<T>>) -> Option<T> {
    lock.read().ok().and_then(|g| g.clone())
}

#[allow(clippy::too_many_arguments)]
fn trigger_discovery(
    info_hash: [u8; 20],
    peer_id: [u8; 20],
    listen_port: u16,
    uploaded: u64,
    picker_opt: Option<&PiecePicker>,
    meta_opt: Option<&TorrentMeta>,
    trackers: &[TrackerDetail],
    next_announce_map: Option<&HashMap<String, Instant>>,
    tracker_client: &TrackerClient,
    dht_opt: Option<&DhtNode>,
    enable_dht: bool,
    bound_ip: Option<IpAddr>,
    event: AnnounceEvent,
    ev_tx: &mpsc::Sender<InternalEvent>,
) {
    let downloaded = picker_opt.map(PiecePicker::verified_bytes).unwrap_or(0);
    let total = meta_opt.map(|m| m.total_length).unwrap_or(16384);
    let left = total.saturating_sub(downloaded);
    let is_private = meta_opt.map(|m| m.is_private).unwrap_or(false);
    let now = Instant::now();

    for tr in trackers {
        if let Some(schedule) = next_announce_map {
            if let Some(&due_at) = schedule.get(&tr.url) {
                if now < due_at {
                    continue;
                }
            }
        }
        let url = tr.url.clone();
        let tc = tracker_client.clone();
        let tx = ev_tx.clone();
        let params = AnnounceParams {
            info_hash,
            peer_id,
            port: listen_port,
            uploaded,
            downloaded,
            left,
            num_want: 200,
            event,
        };
        tokio::spawn(async move {
            match tc.announce_with_bind(&url, &params, bound_ip).await {
                Ok(resp) => {
                    let scrape_res = tc.scrape_with_bind(&url, info_hash, bound_ip).await.ok();
                    let seeders = scrape_res
                        .map(|s| s.seeders.max(resp.seeders))
                        .unwrap_or(resp.seeders);
                    let leechers = scrape_res
                        .map(|s| s.leechers.max(resp.leechers))
                        .unwrap_or(resp.leechers);
                    let completed_downloads = scrape_res.map(|s| s.completed).unwrap_or(0);
                    let _ = tx
                        .send(InternalEvent::TrackerResult {
                            url,
                            status: "Aktywny".into(),
                            peers: resp.peers,
                            seeders,
                            leechers,
                            completed_downloads,
                            interval_secs: Some(resp.interval_secs),
                        })
                        .await;
                }
                Err(e) => {
                    let _ = tx
                        .send(InternalEvent::TrackerResult {
                            url,
                            status: format!("Błąd: {e}"),
                            peers: Vec::new(),
                            seeders: 0,
                            leechers: 0,
                            completed_downloads: 0,
                            interval_secs: None,
                        })
                        .await;
                }
            }
        });
    }

    if enable_dht && !is_private {
        if let Some(dht) = dht_opt.cloned() {
            let tx = ev_tx.clone();
            tokio::spawn(async move {
                let peers = dht
                    .lookup_and_announce(info_hash, (listen_port > 0).then_some(listen_port))
                    .await;
                if !peers.is_empty() {
                    let _ = tx
                        .send(InternalEvent::Cmd(SessionCommand::InjectPeers {
                            peers,
                            source: "DHT".into(),
                        }))
                        .await;
                }
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_peer_message(
    uid: u64,
    msg: PeerMessage,
    state: &mut TorrentState,
    name: &mut String,
    info_hash: [u8; 20],
    download_dir: &std::path::Path,
    config: &EngineConfig,
    super_seeding: bool,
    super_seed_assigned: &mut HashMap<u32, u64>,
    meta_opt: &mut Option<Arc<TorrentMeta>>,
    storage_opt: &mut Option<TorrentStorage>,
    picker_opt: &mut Option<PiecePicker>,
    pending_selected: Option<&[usize]>,
    pending_priorities: Option<&[u8]>,
    pending_sequential: bool,
    meta_collector: &mut MetadataCollector,
    peers: &mut HashMap<u64, PeerState>,
    candidate_queue: &mut VecDeque<(SocketAddr, String)>,
    active_addrs: &HashSet<SocketAddr>,
    ip_filter: &Arc<IpFilter>,
    banned_ips: &Arc<RwLock<HashSet<IpAddr>>>,
    torrents_cache_dir: &Option<PathBuf>,
    cached_files_completed: &mut isize,
    tracker_statuses: &[TrackerDetail],
    web_seed_urls: &[String],
    dl_bytes_tick: &mut u64,
    dht_opt: &Option<DhtNode>,
    ev_tx: &mpsc::Sender<InternalEvent>,
    global_limiter: &Arc<SharedBandwidthLimiter>,
    local_limiter: &Arc<SharedBandwidthLimiter>,
) {
    match msg {
        PeerMessage::KeepAlive => {}
        PeerMessage::Choke => {
            if let Some(p) = peers.get_mut(&uid) {
                p.peer_choking = true;
                p.pipeline.on_snub_or_choke();
                p.in_flight.clear();
            }
            if let Some(ref mut pk) = picker_opt {
                pk.release_peer_requests(uid);
            }
        }
        PeerMessage::Unchoke => {
            if let Some(p) = peers.get_mut(&uid) {
                p.peer_choking = false;
                p.snubbed = false;
                p.last_block_at = Instant::now();
                if let Some(ref mut pk) = picker_opt {
                    fill_peer_pipeline(p, pk);
                }
            }
        }
        PeerMessage::Interested => {
            if let Some(p) = peers.get_mut(&uid) {
                p.peer_interested = true;
                if p.am_choking {
                    p.am_choking = false;
                    let _ = p.tx.try_send(PeerMessage::Unchoke);
                }
            }
        }
        PeerMessage::NotInterested => {
            if let Some(p) = peers.get_mut(&uid) {
                p.peer_interested = false;
            }
        }
        PeerMessage::Have(piece) => {
            if let Some(p) = peers.get_mut(&uid) {
                if meta_opt.is_none() {
                    p.pending_haves.push(piece);
                } else if p.bitfield.set(piece as usize, true) {
                    if let Some(ref mut pk) = picker_opt {
                        pk.add_peer_have(piece);
                        maybe_express_interest_and_fill(p, pk);
                    }
                }
            }
            // BEP 16 Super-Seeding: if a DIFFERENT peer reports Have(piece), unlock the next piece for the original recipient!
            if super_seeding {
                if let Some(&orig_uid) = super_seed_assigned.get(&piece) {
                    if orig_uid != uid {
                        super_seed_assigned.remove(&piece);
                        if let Some(ref pk) = picker_opt {
                            if pk.is_complete() {
                                if let Some(orig_bf) = peers.get(&orig_uid).map(|p| &p.bitfield) {
                                    if let Some(next_p) = pick_super_seed_piece(
                                        pk,
                                        orig_bf,
                                        super_seed_assigned,
                                        peers,
                                    ) {
                                        super_seed_assigned.insert(next_p, orig_uid);
                                        if let Some(op) = peers.get_mut(&orig_uid) {
                                            op.super_seed_offered_piece = Some(next_p);
                                            op.super_seed_offered_at = Instant::now();
                                            let _ = op.tx.try_send(PeerMessage::Have(next_p));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        PeerMessage::Bitfield(raw) => {
            let num_pieces = meta_opt.as_ref().map(|m| m.num_pieces()).unwrap_or(raw.len() * 8);
            if let Some(p) = peers.get_mut(&uid) {
                p.raw_wire_bitfield = Some(raw.clone());
                p.sent_have_all = false;
                if let Some(ref mut pk) = picker_opt {
                    pk.remove_peer_bitfield(&p.bitfield, uid);
                    p.bitfield = BitField::from_wire(&raw, num_pieces);
                    pk.add_peer_bitfield(&p.bitfield);
                    maybe_express_interest_and_fill(p, pk);
                } else {
                    p.bitfield = BitField::from_wire(&raw, num_pieces);
                }
            }
        }
        PeerMessage::HaveAll => {
            if let Some(p) = peers.get_mut(&uid) {
                p.sent_have_all = true;
                let n = meta_opt.as_ref().map(|m| m.num_pieces()).unwrap_or(p.bitfield.len());
                if n > 0 {
                    if let Some(ref mut pk) = picker_opt {
                        pk.remove_peer_bitfield(&p.bitfield, uid);
                        p.bitfield = BitField::new_full(n);
                        pk.add_peer_bitfield(&p.bitfield);
                        maybe_express_interest_and_fill(p, pk);
                    } else {
                        p.bitfield = BitField::new_full(n);
                    }
                }
            }
        }
        PeerMessage::HaveNone => {
            if let Some(p) = peers.get_mut(&uid) {
                p.sent_have_all = false;
                p.raw_wire_bitfield = None;
                let n = meta_opt.as_ref().map(|m| m.num_pieces()).unwrap_or(0);
                p.bitfield = BitField::new_empty(n);
            }
        }
        PeerMessage::AllowedFast(piece) => {
            if let Some(p) = peers.get_mut(&uid) {
                p.allowed_fast_set.insert(piece);
                if let Some(ref mut pk) = picker_opt {
                    fill_peer_pipeline(p, pk);
                }
            }
        }
        PeerMessage::SuggestPiece(_piece) => {}
        PeerMessage::RejectRequest {
            index,
            begin,
            length,
        } => {
            let req = BlockRequest {
                piece: index,
                begin,
                length,
            };
            if let Some(p) = peers.get_mut(&uid) {
                p.in_flight.remove(&req);
            }
            if let Some(ref mut pk) = picker_opt {
                pk.release_single_request(uid, req);
            }
        }
        PeerMessage::Port(dht_port) => {
            if config.enable_dht {
                if let (Some(p), Some(dht)) = (peers.get(&uid), dht_opt.as_ref()) {
                    let dht_addr = SocketAddr::new(p.addr.ip(), dht_port);
                    let dht_c = dht.clone();
                    tokio::spawn(async move {
                        dht_c.add_known_addr(dht_addr).await;
                    });
                }
            }
        }
        PeerMessage::Request {
            index,
            begin,
            length,
        } => {
            if length == 0 || length > 65_536 {
                return;
            }
            let can_serve = peers
                .get(&uid)
                .map(|p| !p.am_choking)
                .unwrap_or(false)
                && picker_opt
                    .as_ref()
                    .map(|pk| pk.bitfield().has(index as usize))
                    .unwrap_or(false);

            if can_serve {
                if let (Some(p), Some(st)) = (peers.get(&uid), storage_opt.as_ref()) {
                    let peer_tx = p.tx.clone();
                    let st_clone = st.clone();
                    let ev_up = ev_tx.clone();
                    let glim = Arc::clone(global_limiter);
                    let llim = Arc::clone(local_limiter);
                    tokio::spawn(async move {
                        if let Ok(block) = st_clone.read_block(index, begin, length).await {
                            let len = block.len();
                            glim.consume_ul(len).await;
                            llim.consume_ul(len).await;
                            if peer_tx
                                .send(PeerMessage::Piece {
                                    index,
                                    begin,
                                    block,
                                })
                                .await
                                .is_ok()
                            {
                                let _ = ev_up
                                    .send(InternalEvent::BlockUploaded { uid, bytes: len })
                                    .await;
                            }
                        }
                    });
                }
            } else if let Some(p) = peers.get(&uid) {
                if p.supports_fast {
                    let _ = p.tx.try_send(PeerMessage::RejectRequest {
                        index,
                        begin,
                        length,
                    });
                }
            }
        }
        PeerMessage::Cancel { .. } => {}
        PeerMessage::Piece {
            index,
            begin,
            block,
        } => {
            let block_len = block.len();
            *dl_bytes_tick += block_len as u64;

            let req = BlockRequest {
                piece: index,
                begin,
                length: block_len as u32,
            };

            if let Some(p) = peers.get_mut(&uid) {
                p.dl_bytes_window += block_len as u64;
                p.last_block_at = Instant::now();
                p.snubbed = false;
                let rtt = p
                    .in_flight
                    .remove(&req)
                    .map(|t0| t0.elapsed())
                    .unwrap_or(Duration::from_millis(40));
                p.pipeline.on_block_received(block_len, rtt);
            }

            if let Some(ref mut pk) = picker_opt {
                let outcome = pk.receive_block(uid, index, begin, &block);

                // Fast Endgame Mode: immediately send Cancel to all other peers holding this block!
                for (other_uid, cancel_req) in outcome.cancel_peers {
                    if let Some(other_peer) = peers.get_mut(&other_uid) {
                        other_peer.in_flight.remove(&cancel_req);
                        let _ = other_peer.tx.try_send(PeerMessage::Cancel {
                            index: cancel_req.piece,
                            begin: cancel_req.begin,
                            length: cancel_req.length,
                        });
                    }
                }

                // Refill delivering peer's pipeline immediately to keep TCP window saturated
                if let Some(p) = peers.get_mut(&uid) {
                    fill_peer_pipeline(p, pk);
                }

                // Offload SHA-1 check & write-back storage if piece finished
                if let (Some((done_piece, piece_bytes)), Some(st)) =
                    (outcome.completed_piece, storage_opt.as_ref())
                {
                    let st_clone = st.clone();
                    let tx_v = ev_tx.clone();
                    let contributors = outcome.completed_contributors;
                    tokio::spawn(async move {
                        let (valid, disk_error) =
                            match st_clone.verify_and_store_piece(done_piece, piece_bytes).await {
                                Ok(()) => (true, None),
                                Err(StorageError::HashMismatch(_)) => (false, None),
                                Err(StorageError::Io(e)) => (false, Some(format_disk_error_pl(&e))),
                                Err(e) => (false, Some(e.to_string())),
                            };
                        let _ = tx_v
                            .send(InternalEvent::PieceVerified {
                                piece: done_piece,
                                valid,
                                contributors,
                                disk_error,
                            })
                            .await;
                    });
                }
            }
        }
        PeerMessage::Extended { ext_id, payload } => {
            if ext_id == 0 {
                if let Ok(ext_hs) = ExtendedHandshake::decode(&payload) {
                    if let Some(ms) = ext_hs.metadata_size {
                        meta_collector.init_size(ms);
                    }
                    if let Some(p) = peers.get_mut(&uid) {
                        p.peer_ut_metadata = ext_hs.ut_metadata_id;
                        p.peer_ut_pex = ext_hs.ut_pex_id;
                        if let Some(v) = ext_hs.client_version {
                            if !v.trim().is_empty() {
                                p.client_name = v;
                            }
                        }
                        if let Some(rq) = ext_hs.reqq {
                            p.pipeline.set_peer_reqq(rq);
                        }
                        // If we need magnet metadata, immediately request pieces!
                        if *state == TorrentState::FetchingMetadata {
                            if let Some(peer_meta_id) = p.peer_ut_metadata {
                                for _ in 0..4 {
                                    if let Some(mp) = meta_collector.next_missing_piece() {
                                        let req = UtMetadataMsg::Request { piece: mp }.encode();
                                        let _ = p.tx.try_send(PeerMessage::Extended {
                                            ext_id: peer_meta_id,
                                            payload: req,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            } else if ext_id == LOCAL_EXT_UT_METADATA {
                if let Ok(umsg) = UtMetadataMsg::decode(&payload) {
                    match umsg {
                        UtMetadataMsg::Request { piece } => {
                            if let (Some(meta), Some(p)) = (meta_opt.as_ref(), peers.get(&uid)) {
                                if let Some(peer_meta_id) = p.peer_ut_metadata {
                                    let start = (piece as usize) * METADATA_PIECE_SIZE;
                                    if start < meta.raw_info.len() {
                                        let end =
                                            (start + METADATA_PIECE_SIZE).min(meta.raw_info.len());
                                        let resp = UtMetadataMsg::Data {
                                            piece,
                                            total_size: meta.raw_info.len(),
                                            block: meta.raw_info.slice(start..end),
                                        };
                                        let _ = p.tx.try_send(PeerMessage::Extended {
                                            ext_id: peer_meta_id,
                                            payload: resp.encode(),
                                        });
                                    } else {
                                        let rej = UtMetadataMsg::Reject { piece }.encode();
                                        let _ = p.tx.try_send(PeerMessage::Extended {
                                            ext_id: peer_meta_id,
                                            payload: rej,
                                        });
                                    }
                                }
                            }
                        }
                        UtMetadataMsg::Data {
                            piece,
                            total_size,
                            block,
                        } => {
                            if *state == TorrentState::FetchingMetadata {
                                if let Some(raw_info) =
                                    meta_collector.insert_piece(piece, total_size, block)
                                {
                                    let tr_urls: Vec<String> =
                                        tracker_statuses.iter().map(|t| t.url.clone()).collect();
                                    if let Ok(parsed_meta) = TorrentMeta::from_info_bytes(
                                        &raw_info,
                                        Some(info_hash),
                                        tr_urls,
                                        web_seed_urls.to_vec(),
                                    ) {
                                        let arc_meta = Arc::new(parsed_meta);
                                        let cache_bytes = config.write_cache_mb.saturating_mul(1024 * 1024);
                                        match TorrentStorage::open_with_cache(
                                            Arc::clone(&arc_meta),
                                            download_dir.to_path_buf(),
                                            config.preallocate_files,
                                            cache_bytes,
                                        )
                                        .await
                                        {
                                            Ok((st, bf, _)) => {
                                                *name = arc_meta.name.clone();
                                                let num_p = arc_meta.num_pieces();
                                                let mut picker = PiecePicker::new_with_priorities(
                                                    Arc::clone(&arc_meta),
                                                    bf,
                                                    pending_selected,
                                                    pending_priorities,
                                                    pending_sequential,
                                                );

                                                // Resize existing peers' bitfields & register availability
                                                for p in peers.values_mut() {
                                                    let mut resized = if p.sent_have_all {
                                                        BitField::new_full(num_p)
                                                    } else if let Some(ref raw) = p.raw_wire_bitfield {
                                                        BitField::from_wire(raw, num_p)
                                                    } else {
                                                        BitField::from_wire(p.bitfield.as_bytes(), num_p)
                                                    };
                                                    for &hp in &p.pending_haves {
                                                        resized.set(hp as usize, true);
                                                    }
                                                    p.pending_haves.clear();
                                                    p.bitfield = resized;
                                                    picker.add_peer_bitfield(&p.bitfield);
                                                    maybe_express_interest_and_fill(p, &mut picker);
                                                }

                                                *state = if picker.is_complete() {
                                                    TorrentState::Seeding
                                                } else {
                                                    TorrentState::Downloading
                                                };
                                                *storage_opt = Some(st);
                                                *picker_opt = Some(picker);
                                                *meta_opt = Some(arc_meta);
                                                *cached_files_completed = -1;
                                                if let Some(ref cache_dir) = torrents_cache_dir {
                                                    let info_path = cache_dir
                                                        .join(format!("{}.info", hex::encode(info_hash)));
                                                    let raw_copy = raw_info;
                                                    tokio::spawn(async move {
                                                        let _ = tokio::fs::write(info_path, raw_copy).await;
                                                    });
                                                }
                                            }
                                            Err(_) => {
                                                *state = TorrentState::Error;
                                            }
                                        }
                                    }
                                } else if let Some(p) = peers.get(&uid) {
                                    if let Some(peer_meta_id) = p.peer_ut_metadata {
                                        if let Some(next_p) = meta_collector.next_missing_piece() {
                                            let req =
                                                UtMetadataMsg::Request { piece: next_p }.encode();
                                            let _ = p.tx.try_send(PeerMessage::Extended {
                                                ext_id: peer_meta_id,
                                                payload: req,
                                            });
                                        }
                                    }
                                }
                            }
                        }
                        UtMetadataMsg::Reject { .. } => {}
                    }
                }
            } else if ext_id == LOCAL_EXT_UT_PEX && config.enable_pex {
                if let Ok(pex) = UtPexMsg::decode(&payload) {
                    let guard_banned = banned_ips.read().ok();
                    for addr in pex.added {
                        let is_banned = guard_banned
                            .as_ref()
                            .map(|b| b.contains(&addr.ip()))
                            .unwrap_or(false);
                        if !is_banned
                            && !active_addrs.contains(&addr)
                            && !(config.enable_ip_filter && ip_filter.is_blocked(addr.ip()))
                            && candidate_queue.len() < 4000
                        {
                            candidate_queue.push_back((addr, "PEX".to_string()));
                        }
                    }
                }
            }
        }
        PeerMessage::Unknown { .. } => {}
    }
}

fn is_network_active(state: TorrentState, killswitch_active: bool) -> bool {
    !killswitch_active
        && matches!(
            state,
            TorrentState::FetchingMetadata | TorrentState::Downloading | TorrentState::Seeding
        )
}

fn active_state_for_picker(picker: Option<&PiecePicker>) -> TorrentState {
    match picker {
        Some(pk) if pk.is_complete() => TorrentState::Seeding,
        Some(_) => TorrentState::Downloading,
        None => TorrentState::FetchingMetadata,
    }
}

fn disconnect_all_peers(
    peers: &mut HashMap<u64, PeerState>,
    connecting_addrs: &mut HashSet<SocketAddr>,
    active_addrs: &mut HashSet<SocketAddr>,
    peer_uid_to_ip: &mut HashMap<u64, IpAddr>,
    super_seed_assigned: &mut HashMap<u32, u64>,
    picker_opt: Option<&mut PiecePicker>,
) {
    for p in peers.values() {
        let _ = p.tx.try_send(PeerMessage::Choke);
    }
    peers.clear();
    connecting_addrs.clear();
    active_addrs.clear();
    peer_uid_to_ip.clear();
    super_seed_assigned.clear();
    if let Some(pk) = picker_opt {
        pk.release_all_requests();
    }
}

/// BEP 16 Super-Seeding piece selector: pick a piece the target peer lacks,
/// prioritizing pieces held by the fewest other peers and not currently offered elsewhere.
fn pick_super_seed_piece(
    picker: &PiecePicker,
    peer_bf: &BitField,
    assigned: &HashMap<u32, u64>,
    peers: &HashMap<u64, PeerState>,
) -> Option<u32> {
    let total = picker.bitfield().len();
    let mut best: Option<(usize, u32)> = None;
    for idx in 0..total {
        let p = idx as u32;
        if !picker.bitfield().has(idx) || peer_bf.has(idx) || assigned.contains_key(&p) {
            continue;
        }
        let owners = peers.values().filter(|pr| pr.bitfield.has(idx)).count();
        match best {
            None => best = Some((owners, p)),
            Some((best_cnt, _)) if owners < best_cnt => {
                best = Some((owners, p));
                if owners == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    best.map(|(_, p)| p)
}

fn maybe_express_interest_and_fill(peer: &mut PeerState, picker: &mut PiecePicker) {
    let interesting = picker.peer_has_interesting_piece(&peer.bitfield);
    if interesting && !peer.am_interested {
        peer.am_interested = true;
        let _ = peer.tx.try_send(PeerMessage::Interested);
    } else if !interesting && peer.am_interested {
        peer.am_interested = false;
        let _ = peer.tx.try_send(PeerMessage::NotInterested);
    }
    fill_peer_pipeline(peer, picker);
}

fn fill_peer_pipeline(peer: &mut PeerState, picker: &mut PiecePicker) {
    if peer.peer_choking && peer.allowed_fast_set.is_empty() {
        return;
    }
    let target = peer.pipeline.limit();
    if peer.in_flight.len() >= target {
        return;
    }
    let needed = target - peer.in_flight.len();
    let new_reqs = picker.pick_blocks(peer.uid, &peer.bitfield, needed);
    let now = Instant::now();
    for req in new_reqs {
        if peer.peer_choking && !peer.allowed_fast_set.contains(&req.piece) {
            picker.release_single_request(peer.uid, req);
            continue;
        }
        if peer
            .tx
            .try_send(PeerMessage::Request {
                index: req.piece,
                begin: req.begin,
                length: req.length,
            })
            .is_ok()
        {
            peer.in_flight.insert(req, now);
        } else {
            picker.release_single_request(peer.uid, req);
            break;
        }
    }
}

fn refill_all_peers(peers: &mut HashMap<u64, PeerState>, picker_opt: Option<&mut PiecePicker>) {
    let Some(picker) = picker_opt else {
        return;
    };
    let mut order: Vec<u64> = peers.keys().copied().collect();
    order.sort_by_key(|uid| std::cmp::Reverse(peers[uid].dl_bps));
    for uid in order {
        if let Some(p) = peers.get_mut(&uid) {
            maybe_express_interest_and_fill(p, picker);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn dial_candidates(
    budget: usize,
    state: TorrentState,
    killswitch_active: bool,
    bound_ip: Option<IpAddr>,
    config: &EngineConfig,
    info_hash: [u8; 20],
    peer_id: [u8; 20],
    utp_actor: &Arc<RwLock<Option<UtpMultiplexer>>>,
    ev_tx: &mpsc::Sender<InternalEvent>,
    global_limiter: &Arc<SharedBandwidthLimiter>,
    local_limiter: &Arc<SharedBandwidthLimiter>,
    peers: &HashMap<u64, PeerState>,
    banned_ips: &Arc<RwLock<HashSet<IpAddr>>>,
    next_peer_uid: &mut u64,
    connecting_addrs: &mut HashSet<SocketAddr>,
    active_addrs: &mut HashSet<SocketAddr>,
    candidate_queue: &mut VecDeque<(SocketAddr, String)>,
) {
    if !is_network_active(state, killswitch_active) {
        return;
    }
    let utp_snap = read_opt(utp_actor);
    let mut remaining = budget;
    while peers.len() < config.max_peers_per_torrent
        && connecting_addrs.len() < MAX_HALF_OPEN_PER_TORRENT
        && remaining > 0
    {
        let Some((addr, source)) = candidate_queue.pop_front() else {
            break;
        };
        let is_banned = banned_ips
            .read()
            .map(|b| b.contains(&addr.ip()))
            .unwrap_or(false);
        if is_banned || active_addrs.contains(&addr) {
            continue;
        }
        remaining -= 1;
        let uid = *next_peer_uid;
        *next_peer_uid += 1;
        active_addrs.insert(addr);
        connecting_addrs.insert(addr);
        spawn_outbound_peer_task(
            uid,
            addr,
            source,
            info_hash,
            peer_id,
            config.enable_mse,
            config.require_encryption,
            config.enable_utp,
            bound_ip,
            utp_snap.clone(),
            ev_tx.clone(),
            Arc::clone(global_limiter),
            Arc::clone(local_limiter),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_webseed_jobs(
    config: &EngineConfig,
    state: TorrentState,
    killswitch_active: bool,
    bound_ip: Option<IpAddr>,
    web_seed_urls: &[String],
    webseed_in_flight: &mut usize,
    meta_opt: &Option<Arc<TorrentMeta>>,
    picker_opt: &mut Option<PiecePicker>,
    webseed_client: &WebSeedClient,
    global_limiter: &Arc<SharedBandwidthLimiter>,
    local_limiter: &Arc<SharedBandwidthLimiter>,
    ev_tx: &mpsc::Sender<InternalEvent>,
) {
    if killswitch_active
        || !config.enable_webseeds
        || state != TorrentState::Downloading
        || web_seed_urls.is_empty()
    {
        return;
    }
    let (Some(ref meta), Some(ref mut pk)) = (meta_opt, picker_opt) else {
        return;
    };
    while *webseed_in_flight < MAX_WEBSEED_CONCURRENCY {
        let Some(piece_idx) = pk.pick_webseed_piece() else {
            break;
        };
        *webseed_in_flight += 1;
        let ws_client = webseed_client.clone();
        let ws_url = web_seed_urls[piece_idx as usize % web_seed_urls.len()].clone();
        let ws_meta = Arc::clone(meta);
        let ws_ev = ev_tx.clone();
        let glim = Arc::clone(global_limiter);
        let llim = Arc::clone(local_limiter);
        tokio::spawn(async move {
            let res = ws_client
                .fetch_piece_with_bind(&ws_url, &ws_meta, piece_idx, bound_ip)
                .await
                .map_err(|e| e.to_string());
            if let Ok(ref bytes) = res {
                let len = bytes.len();
                glim.consume_dl(len).await;
                llim.consume_dl(len).await;
            }
            let _ = ws_ev
                .send(InternalEvent::WebSeedPiece {
                    piece: piece_idx,
                    result: res,
                })
                .await;
        });
    }
}

async fn connect_configured_tcp(
    addr: SocketAddr,
    dur: Duration,
    bind_ip: Option<IpAddr>,
) -> Option<tokio::net::TcpStream> {
    let sock = match (addr, bind_ip) {
        (SocketAddr::V4(_), Some(IpAddr::V4(v4))) => {
            let s = TcpSocket::new_v4().ok()?;
            s.bind(SocketAddr::new(IpAddr::V4(v4), 0)).ok()?;
            s
        }
        (SocketAddr::V6(_), Some(IpAddr::V6(v6))) => {
            let s = TcpSocket::new_v6().ok()?;
            s.bind(SocketAddr::new(IpAddr::V6(v6), 0)).ok()?;
            s
        }
        (_, Some(_)) => return None, // Enforce interface IP family match
        (SocketAddr::V4(_), None) => TcpSocket::new_v4().ok()?,
        (SocketAddr::V6(_), None) => TcpSocket::new_v6().ok()?,
    };
    let _ = sock.set_nodelay(true);
    let _ = sock.set_recv_buffer_size(4 * 1024 * 1024);
    let _ = sock.set_send_buffer_size(2 * 1024 * 1024);
    let stream = timeout(dur, sock.connect(addr)).await.ok()?.ok()?;
    let _ = stream.set_nodelay(true);
    Some(stream)
}

async fn try_bt_handshake<S>(
    mut stream: S,
    info_hash: [u8; 20],
    peer_id: [u8; 20],
) -> Option<(S, Handshake)>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let our_hs = Handshake::new(info_hash, peer_id).to_bytes();
    if timeout(Duration::from_millis(2500), stream.write_all(&our_hs))
        .await
        .is_err()
    {
        return None;
    }
    let _ = timeout(Duration::from_millis(1000), stream.flush()).await;

    let mut rx_hs = [0u8; HANDSHAKE_LEN];
    let Ok(Ok(_)) = timeout(Duration::from_millis(2500), stream.read_exact(&mut rx_hs)).await
    else {
        return None;
    };
    let Ok(remote_hs) = Handshake::from_bytes(&rx_hs) else {
        return None;
    };
    if remote_hs.info_hash != info_hash || remote_hs.peer_id == peer_id {
        return None;
    }
    Some((stream, remote_hs))
}

#[allow(clippy::too_many_arguments)]
fn spawn_outbound_peer_task(
    uid: u64,
    addr: SocketAddr,
    source: String,
    info_hash: [u8; 20],
    peer_id: [u8; 20],
    enable_mse: bool,
    require_encryption: bool,
    enable_utp: bool,
    bind_ip: Option<IpAddr>,
    utp_mux: Option<UtpMultiplexer>,
    ev_tx: mpsc::Sender<InternalEvent>,
    global_limiter: Arc<SharedBandwidthLimiter>,
    local_limiter: Arc<SharedBandwidthLimiter>,
) {
    tokio::spawn(async move {
        let mut ready: Option<(BoxedPeerStream, Handshake, String)> = None;

        // 1. Plain TCP + BitTorrent handshake FIRST (only if encryption-only is OFF)
        if !require_encryption {
            if let Some(tcp) = connect_configured_tcp(addr, Duration::from_secs(3), bind_ip).await {
                if let Some((s, hs)) = try_bt_handshake(tcp, info_hash, peer_id).await {
                    ready = Some((Box::new(s), hs, source.clone()));
                }
            }
        }

        // 2. Encrypted MSE/PE RC4 handshake (required when require_encryption, fallback otherwise)
        if ready.is_none() && (require_encryption || (enable_mse && source != "direct")) {
            if let Some(tcp) =
                connect_configured_tcp(addr, Duration::from_millis(2500), bind_ip).await
            {
                if let Ok(Ok(mse_stream)) =
                    timeout(Duration::from_secs(3), connect_mse(tcp, info_hash)).await
                {
                    if let Some((s, hs)) = try_bt_handshake(mse_stream, info_hash, peer_id).await {
                        ready = Some((Box::new(s), hs, format!("{source} (MSE)")));
                    }
                }
            }
        }

        // 3. Fallback to BEP 29 uTP over UDP (supports bound_ip & MSE over uTP)
        if ready.is_none() && enable_utp {
            if let Some(mux) = utp_mux {
                let family_ok = mux
                    .bound_ip()
                    .or(bind_ip)
                    .is_none_or(|b| b.is_ipv4() == addr.is_ipv4());
                if family_ok {
                    if !require_encryption {
                        if let Some(utp_stream) = mux.connect(addr).await {
                            if let Some((s, hs)) =
                                try_bt_handshake(utp_stream, info_hash, peer_id).await
                            {
                                ready = Some((Box::new(s), hs, format!("{source} (uTP)")));
                            }
                        }
                    }
                    if ready.is_none() && (require_encryption || (enable_mse && source != "direct"))
                    {
                        if let Some(utp_stream) = mux.connect(addr).await {
                            if let Ok(Ok(mse_stream)) =
                                timeout(Duration::from_secs(3), connect_mse(utp_stream, info_hash))
                                    .await
                            {
                                if let Some((s, hs)) =
                                    try_bt_handshake(mse_stream, info_hash, peer_id).await
                                {
                                    ready =
                                        Some((Box::new(s), hs, format!("{source} (uTP MSE)")));
                                }
                            }
                        }
                    }
                }
            }
        }

        let Some((stream, remote_hs, effective_source)) = ready else {
            let _ = ev_tx.send(InternalEvent::PeerClosed { uid, addr }).await;
            return;
        };

        run_framed_peer_loop(
            uid,
            stream,
            addr,
            effective_source,
            remote_hs,
            ev_tx,
            global_limiter,
            local_limiter,
        )
        .await;
    });
}

#[allow(clippy::too_many_arguments)]
fn spawn_inbound_peer_task(
    uid: u64,
    mut stream: BoxedPeerStream,
    addr: SocketAddr,
    source: String,
    remote_hs: Handshake,
    info_hash: [u8; 20],
    peer_id: [u8; 20],
    ev_tx: mpsc::Sender<InternalEvent>,
    global_limiter: Arc<SharedBandwidthLimiter>,
    local_limiter: Arc<SharedBandwidthLimiter>,
) {
    tokio::spawn(async move {
        if remote_hs.peer_id == peer_id {
            let _ = ev_tx.send(InternalEvent::PeerClosed { uid, addr }).await;
            return;
        }
        let our_hs = Handshake::new(info_hash, peer_id).to_bytes();
        if timeout(Duration::from_secs(5), stream.write_all(&our_hs))
            .await
            .is_err()
        {
            let _ = ev_tx.send(InternalEvent::PeerClosed { uid, addr }).await;
            return;
        }
        let _ = stream.flush().await;
        run_framed_peer_loop(
            uid,
            stream,
            addr,
            source,
            remote_hs,
            ev_tx,
            global_limiter,
            local_limiter,
        )
        .await;
    });
}

#[allow(clippy::too_many_arguments)]
async fn run_framed_peer_loop<S>(
    uid: u64,
    stream: S,
    addr: SocketAddr,
    source: String,
    remote_hs: Handshake,
    ev_tx: mpsc::Sender<InternalEvent>,
    global_limiter: Arc<SharedBandwidthLimiter>,
    local_limiter: Arc<SharedBandwidthLimiter>,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (out_tx, mut out_rx) = mpsc::channel::<PeerMessage>(1024);
    if ev_tx
        .send(InternalEvent::PeerHandshakeOk {
            uid,
            addr,
            source,
            remote_hs,
            tx: out_tx,
        })
        .await
        .is_err()
    {
        return;
    }

    let mut framed = Framed::with_capacity(stream, PeerCodec, 512 * 1024);
    let mut keepalive_tick = tokio::time::interval(Duration::from_secs(60));
    keepalive_tick.tick().await;

    loop {
        tokio::select! {
            biased;
            Some(outbound) = out_rx.recv() => {
                if framed.feed(outbound).await.is_err() {
                    break;
                }
                // Batch-drain queued outbound messages into a single syscall flush!
                while let Ok(more) = out_rx.try_recv() {
                    if framed.feed(more).await.is_err() {
                        break;
                    }
                }
                if framed.flush().await.is_err() {
                    break;
                }
            }
            maybe_in = framed.next() => {
                match maybe_in {
                    Some(Ok(msg)) => {
                        if let PeerMessage::Piece { ref block, .. } = msg {
                            global_limiter.consume_dl(block.len()).await;
                            local_limiter.consume_dl(block.len()).await;
                        }
                        if ev_tx.send(InternalEvent::PeerWire { uid, msg }).await.is_err() {
                            break;
                        }
                    }
                    _ => break,
                }
            }
            _ = keepalive_tick.tick() => {
                if framed.send(PeerMessage::KeepAlive).await.is_err() {
                    break;
                }
            }
        }
    }

    let _ = ev_tx.send(InternalEvent::PeerClosed { uid, addr }).await;
}

fn compute_file_details(
    meta: &TorrentMeta,
    storage: &TorrentStorage,
    picker: &PiecePicker,
) -> Vec<FileDetail> {
    let per_file = storage.per_file_downloaded(picker.bitfield());
    let sel_flags = picker.selected_files();
    let priorities = picker.file_priorities();
    meta.files
        .iter()
        .enumerate()
        .zip(per_file)
        .map(|((idx, f), dl)| FileDetail {
            index: idx,
            path: f.display_path.clone(),
            length: f.length,
            downloaded_bytes: dl,
            progress: if f.length > 0 {
                (dl as f64 / f.length as f64).clamp(0.0, 1.0)
            } else {
                1.0
            },
            selected: sel_flags.get(idx).copied().unwrap_or(true),
            priority: priorities.get(idx).copied().unwrap_or(1),
        })
        .collect()
}

fn build_canonical_magnet_uri(info_hash: [u8; 20], name: &str, trackers: &[TrackerDetail]) -> String {
    let mut uri = format!(
        "magnet:?xt=urn:btih:{}&dn={}",
        hex::encode(info_hash),
        percent_encode_bytes(name.as_bytes())
    );
    for tr in trackers.iter().take(6) {
        uri.push_str("&tr=");
        uri.push_str(&percent_encode_bytes(tr.url.as_bytes()));
    }
    uri
}

fn build_canonical_magnet_uri_urls(info_hash_hex: &str, name: &str, trackers: &[String]) -> String {
    let mut uri = format!(
        "magnet:?xt=urn:btih:{}&dn={}",
        info_hash_hex,
        percent_encode_bytes(name.as_bytes())
    );
    for tr in trackers.iter().take(6) {
        uri.push_str("&tr=");
        uri.push_str(&percent_encode_bytes(tr.as_bytes()));
    }
    uri
}

fn peer_id_to_client(peer_id: &[u8; 20]) -> String {
    if peer_id[0] == b'-' && peer_id[7] == b'-' {
        let code = &peer_id[1..3];
        let ver = String::from_utf8_lossy(&peer_id[3..7]);
        let family = match code {
            b"TT" => "TurboTorrent",
            b"qB" => "qBittorrent",
            b"TR" => "Transmission",
            b"UT" => "µTorrent",
            b"LT" | b"lt" => "libtorrent",
            b"DE" => "Deluge",
            b"AZ" => "Vuze",
            _ => "BitTorrent",
        };
        format!("{family} {ver}")
    } else {
        "Peer Wire".to_string()
    }
}

#[allow(clippy::too_many_arguments)]
fn build_initial_details(
    id: &str,
    name: &str,
    state: TorrentState,
    meta: Option<&TorrentMeta>,
    picker: Option<&PiecePicker>,
    storage: Option<&TorrentStorage>,
    uploaded_bytes: u64,
    download_dir: &std::path::Path,
    added_at_unix: u64,
    trackers: &[String],
    max_download_kbps: u64,
    max_upload_kbps: u64,
    ratio_limit: Option<f64>,
    seeding_time_limit_mins: Option<u64>,
    seeded_seconds: u64,
    super_seeding: bool,
    category: &str,
    tags: &[String],
) -> TorrentDetails {
    let total_bytes = picker
        .map(PiecePicker::wanted_total_bytes)
        .or_else(|| meta.map(|m| m.total_length))
        .unwrap_or(0);
    let downloaded_bytes = picker.map(PiecePicker::verified_bytes).unwrap_or(0);
    let progress = if total_bytes > 0 {
        (downloaded_bytes as f64 / total_bytes as f64).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let ratio = if downloaded_bytes > 0 {
        uploaded_bytes as f64 / downloaded_bytes as f64
    } else {
        0.0
    };

    let files = match (meta, storage, picker) {
        (Some(m), Some(st), Some(pk)) => compute_file_details(m, st, pk),
        _ => Vec::new(),
    };
    let piece_states = picker
        .map(|pk| pk.piece_map_buckets(120))
        .unwrap_or_default();
    let magnet_uri = build_canonical_magnet_uri_urls(id, name, trackers);

    TorrentDetails {
        summary: TorrentSummary {
            id: id.to_string(),
            info_hash: id.to_string(),
            name: name.to_string(),
            state,
            progress,
            total_bytes,
            downloaded_bytes,
            uploaded_bytes,
            download_bps: 0,
            upload_bps: 0,
            peak_download_bps: 0,
            seeds_connected: 0,
            peers_connected: 0,
            seeds_known: 0,
            leechers_known: 0,
            completed_known: 0,
            eta_seconds: None,
            ratio,
            in_flight_requests: 0,
            disk_queue_depth: 0,
            endgame: false,
            sequential: picker.map(PiecePicker::is_sequential).unwrap_or(false),
            download_dir: download_dir.to_string_lossy().into_owned(),
            added_at_unix,
            error_message: None,
            queue_position: 0,
            max_download_kbps,
            max_upload_kbps,
            ratio_limit,
            seeding_time_limit_mins,
            seeded_seconds,
            super_seeding,
            category: category.to_string(),
            tags: tags.to_vec(),
        },
        files,
        peers: Vec::new(),
        trackers: trackers
            .iter()
            .map(|u| TrackerDetail {
                url: u.clone(),
                kind: if u.starts_with("udp://") {
                    "UDP".into()
                } else {
                    "HTTP/HTTPS".into()
                },
                status: "Inicjalizacja".into(),
                peers_found: 0,
                seeders: 0,
                leechers: 0,
                completed_downloads: 0,
            })
            .collect(),
        speed_history: Vec::new(),
        disk_queue_depth: 0,
        in_flight_requests: 0,
        piece_count: meta.map(|m| m.num_pieces()).unwrap_or(0),
        pieces_completed: picker.map(PiecePicker::completed_pieces).unwrap_or(0),
        piece_length: meta.map(|m| m.piece_length).unwrap_or(0),
        dht_nodes: 0,
        piece_states,
        magnet_uri,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_live_details(
    id: &str,
    info_hash: [u8; 20],
    name: &str,
    state: TorrentState,
    meta: Option<&TorrentMeta>,
    picker: Option<&PiecePicker>,
    storage: Option<&TorrentStorage>,
    cached_files: &[FileDetail],
    uploaded_bytes: u64,
    download_bps: u64,
    upload_bps: u64,
    peak_download_bps: u64,
    peers: &HashMap<u64, PeerState>,
    trackers: &[TrackerDetail],
    speed_history: &VecDeque<SpeedPoint>,
    download_dir: &std::path::Path,
    added_at_unix: u64,
    error_message: Option<String>,
    dht_nodes: usize,
    max_download_kbps: u64,
    max_upload_kbps: u64,
    ratio_limit: Option<f64>,
    seeding_time_limit_mins: Option<u64>,
    seeded_seconds: u64,
    super_seeding: bool,
    category: &str,
    tags: &[String],
) -> TorrentDetails {
    let total_bytes = picker
        .map(PiecePicker::wanted_total_bytes)
        .or_else(|| meta.map(|m| m.total_length))
        .unwrap_or(0);
    let downloaded_bytes = picker.map(PiecePicker::verified_bytes).unwrap_or(0);
    let progress = if total_bytes > 0 {
        (downloaded_bytes as f64 / total_bytes as f64).clamp(0.0, 1.0)
    } else if state == TorrentState::Seeding {
        1.0
    } else {
        0.0
    };

    let remaining = total_bytes.saturating_sub(downloaded_bytes);
    let eta_seconds = if state == TorrentState::Downloading && download_bps > 0 && remaining > 0 {
        Some(remaining / download_bps)
    } else if remaining == 0 && total_bytes > 0 {
        Some(0)
    } else {
        None
    };

    let ratio = if downloaded_bytes > 0 {
        uploaded_bytes as f64 / downloaded_bytes as f64
    } else {
        0.0
    };

    let seeds_connected = peers.values().filter(|p| p.bitfield.is_complete()).count();
    let peers_connected = peers.len();
    let seeds_known = trackers.iter().map(|t| t.seeders).max().unwrap_or(0);
    let leechers_known = trackers.iter().map(|t| t.leechers).max().unwrap_or(0);
    let completed_known = trackers
        .iter()
        .map(|t| t.completed_downloads)
        .max()
        .unwrap_or(0);

    let in_flight_requests: usize = peers.values().map(|p| p.in_flight.len()).sum();
    let disk_queue_depth = storage.map(TorrentStorage::disk_queue_depth).unwrap_or(0);
    let endgame = picker.map(PiecePicker::is_endgame).unwrap_or(false);

    let mut peer_details: Vec<PeerDetail> = peers
        .values()
        .map(|p| {
            let p_prog = if !p.bitfield.is_empty() {
                p.bitfield.count_ones() as f64 / p.bitfield.len() as f64
            } else {
                0.0
            };
            PeerDetail {
                addr: p.addr.to_string(),
                client: p.client_name.clone(),
                download_bps: p.dl_bps,
                upload_bps: p.ul_bps,
                progress: p_prog,
                in_flight: p.in_flight.len(),
                pipeline_limit: p.pipeline.limit(),
                rtt_ms: p.pipeline.rtt_ms(),
                is_seed: p.bitfield.is_complete(),
                peer_choking: p.peer_choking,
                snubbed: p.snubbed,
                source: p.source.clone(),
            }
        })
        .collect();
    peer_details.sort_by_key(|a| std::cmp::Reverse(a.download_bps));

    let piece_states = picker
        .map(|pk| pk.piece_map_buckets(120))
        .unwrap_or_default();
    let magnet_uri = build_canonical_magnet_uri(info_hash, name, trackers);

    TorrentDetails {
        summary: TorrentSummary {
            id: id.to_string(),
            info_hash: hex::encode(info_hash),
            name: name.to_string(),
            state,
            progress,
            total_bytes,
            downloaded_bytes,
            uploaded_bytes,
            download_bps,
            upload_bps,
            peak_download_bps,
            seeds_connected,
            peers_connected,
            seeds_known,
            leechers_known,
            completed_known,
            eta_seconds,
            ratio,
            in_flight_requests,
            disk_queue_depth,
            endgame,
            sequential: picker.map(PiecePicker::is_sequential).unwrap_or(false),
            download_dir: download_dir.to_string_lossy().into_owned(),
            added_at_unix,
            error_message,
            queue_position: 0,
            max_download_kbps,
            max_upload_kbps,
            ratio_limit,
            seeding_time_limit_mins,
            seeded_seconds,
            super_seeding,
            category: category.to_string(),
            tags: tags.to_vec(),
        },
        files: cached_files.to_vec(),
        peers: peer_details,
        trackers: trackers.to_vec(),
        speed_history: speed_history.iter().cloned().collect(),
        disk_queue_depth,
        in_flight_requests,
        piece_count: meta.map(|m| m.num_pieces()).unwrap_or(0),
        pieces_completed: picker.map(PiecePicker::completed_pieces).unwrap_or(0),
        piece_length: meta.map(|m| m.piece_length).unwrap_or(0),
        dht_nodes,
        piece_states,
        magnet_uri,
    }
}

fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
