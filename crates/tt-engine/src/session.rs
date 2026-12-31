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

tokio::task_local! {static NET:tokio::sync::watch::Sender<(u64,bool)>;}
fn spawn_network(f: impl std::future::Future<Output = ()> + Send + 'static) {
    let mut rx = NET.with(|tx| tx.subscribe());
    if rx.borrow().1 {
        return;
    }
    tokio::spawn(async move {
        tokio::select! {biased;_ = rx.changed()=>{},_ = f=>{}}
    });
}
pub enum SessionCommand {
    ReadMedia(usize, u64, u32, tokio::sync::oneshot::Sender<Option<Bytes>>),
    Pause,
    Resume,
    SetQueued(bool),
    Stop {
        delete_files: bool,
    },
    AddIncomingPeer {
        stream: BoxedPeerStream,
        addr: SocketAddr,
        remote_hs: Handshake,
        source: String,
    },
    InjectPeers {
        peers: Vec<SocketAddr>,
        source: String,
    },
    UpdateConfig(EngineConfig),
    UpdateOptions(UpdateTorrentOptions),
    UpdateIpFilter(Arc<IpFilter>),
    SetKillSwitch {
        active: bool,
        bound_ip: Option<IpAddr>,
    },
    Reannounce,
    AddTracker(String),
    ForceRecheck,
    MoveStorage {
        new_dir: PathBuf,
        reply: oneshot::Sender<Result<(), String>>,
    },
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
    net: tokio::sync::watch::Sender<(u64, bool)>,
    pub id: String,
    pub info_hash: [u8; 20],
    cmd_tx: mpsc::Sender<SessionCommand>,
    snapshot: Arc<RwLock<TorrentDetails>>,
}

impl TorrentHandle {
    pub fn cancel_network(&self) {
        self.net.send_modify(|x| {
            x.0 = x.0.wrapping_add(1);
            x.1 = true;
        })
    }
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

pub async fn spawn_torrent_session(
    args: SessionSpawnArgs,
) -> Result<TorrentHandle, crate::types::EngineError> {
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

    let (net, _) = tokio::sync::watch::channel((0u64, args.initial_killswitch));
    tokio::spawn(NET.scope(net.clone(),async move {
 let mut config=args.config;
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
                            SessionCommand::ReadMedia(index,offset,limit,tx)=>{
 let read=async{
 let (meta,pk,st)=(meta_opt.as_ref()?,picker_opt.as_ref()?,storage_opt.as_ref()?);
 let file=meta.files.get(index)?;
 if !pk.selected_files().get(index).copied()?||offset>=file.length{return None}
 let global=file.offset.checked_add(offset)?;
 let piece=u32::try_from(global/meta.piece_length as u64).ok()?;
 if !pk.bitfield().has(piece as usize){return None}
 let begin=(global%meta.piece_length as u64)as u32;
 let count=(file.length-offset).min(limit as u64).min((meta.piece_size(piece)-begin)as u64);
 st.read_block(piece,begin,count as u32).await.ok()
 }.await;let _=tx.send(read);
 }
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
                                if changed || NET.with(|tx|tx.borrow().1!=active) {
 NET.with(|tx|tx.send_modify(|x|{x.0=x.0.wrapping_add(1);x.1=active;}));
 webseed_in_flight=0;tracker_next_announce.clear();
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
    }));

    Ok(TorrentHandle {
        net,
        id,
        info_hash,
        cmd_tx,
        snapshot,
    })
}

fn read_opt<T: Clone>(lock: &RwLock<Option<T>>) -> Option<T> {
    lock.read().ok().and_then(|g| g.clone())
}

mod discover;
use discover::*;
mod peer;
use peer::*;
mod stats;
use stats::*;
