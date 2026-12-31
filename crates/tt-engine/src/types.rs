use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tt_proto::{TorrentFormat, BLOCK_SIZE};

pub const MIN_PIPELINE_DEPTH: usize = 8;
pub const MAX_PIPELINE_DEPTH: usize = 1024;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("protocol error: {0}")]
    Proto(#[from] tt_proto::ProtoError),
    #[error("storage error: {0}")]
    Storage(#[from] tt_storage::StorageError),
    #[error("discovery error: {0}")]
    Discovery(#[from] tt_discovery::DiscoveryError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("torrent '{0}' already exists")]
    AlreadyExists(String),
    #[error("torrent '{0}' not found")]
    NotFound(String),
    #[error("invalid request: {0}")]
    InvalidRequest(String),
}

fn reserve_default() -> u64 {
    2048
}
fn default_true() -> bool {
    true
}
fn default_sched_start() -> u8 {
    8
}
fn default_sched_end() -> u8 {
    22
}
fn default_active_queue() -> usize {
    5
}
fn default_priority() -> u8 {
    1
}
fn default_none_str() -> String {
    "none".to_string()
}
fn default_write_cache_mb() -> usize {
    128
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineConfig {
    pub download_dir: String,
    pub listen_port: u16,
    pub max_peers_per_torrent: usize,
    pub max_download_kbps: u64, // 0 = unlimited
    pub max_upload_kbps: u64,   // 0 = unlimited
    pub enable_dht: bool,
    pub enable_pex: bool,
    pub enable_webseeds: bool,
    pub tcp_only_priority: bool,
    pub preallocate_files: bool,
    #[serde(default)]
    pub watch_folder: String,
    #[serde(default)]
    pub watch_archive: bool,
    #[serde(default)]
    pub gaming_mode: bool,
    #[serde(default = "reserve_default")]
    pub reserve_mib: u64,
    #[serde(default)]
    pub sort_extension: String,
    #[serde(default)]
    pub sort_destination: String,
    #[serde(default = "default_true")]
    pub enable_upnp: bool,
    #[serde(default = "default_true")]
    pub enable_mse: bool,
    #[serde(default = "default_true")]
    pub enable_utp: bool,
    #[serde(default = "default_true")]
    pub enable_lpd: bool,
    #[serde(default)]
    pub scheduler_enabled: bool,
    #[serde(default = "default_sched_start")]
    pub scheduler_start_hour: u8,
    #[serde(default = "default_sched_end")]
    pub scheduler_end_hour: u8,
    #[serde(default)]
    pub scheduler_dl_kbps: u64,
    #[serde(default)]
    pub scheduler_ul_kbps: u64,
    #[serde(default)]
    pub enable_ip_filter: bool,
    #[serde(default)]
    pub ip_blocklist_text: String,
    #[serde(default = "default_true")]
    pub enable_public_trackers: bool,
    #[serde(default = "default_active_queue")]
    pub max_active_downloads: usize, // 0 = unlimited
    #[serde(default = "default_active_queue")]
    pub max_active_seeds: usize, // 0 = unlimited
    #[serde(default)]
    pub require_encryption: bool,
    #[serde(default)]
    pub bind_interface: String, // Empty = any; IP or adapter name -> activates kill-switch if missing
    #[serde(default)]
    pub api_auth_token: String,
    #[serde(default)]
    pub update_check_url: String,
    #[serde(default)]
    pub incomplete_dir: String,
    #[serde(default = "default_none_str")]
    pub on_complete_action: String, // "none" | "quit" | "sleep" | "shutdown"
    #[serde(default = "default_write_cache_mb")]
    pub write_cache_mb: usize,
}

impl Default for EngineConfig {
    fn default() -> Self {
        let default_dir = default_downloads_dir();
        Self {
            download_dir: default_dir.to_string_lossy().into_owned(),
            listen_port: if cfg!(test) { 0 } else { 51413 },
            max_peers_per_torrent: 800,
            max_download_kbps: 0,
            max_upload_kbps: 0,
            enable_dht: true,
            enable_pex: true,
            enable_webseeds: true,
            tcp_only_priority: true,
            preallocate_files: true,
            watch_folder: String::new(),
            watch_archive: false,
            gaming_mode: false,
            reserve_mib: reserve_default(),
            sort_extension: String::new(),
            sort_destination: String::new(),
            enable_upnp: true,
            enable_mse: true,
            enable_utp: true,
            enable_lpd: true,
            scheduler_enabled: false,
            scheduler_start_hour: 8,
            scheduler_end_hour: 22,
            scheduler_dl_kbps: 0,
            scheduler_ul_kbps: 0,
            enable_ip_filter: false,
            ip_blocklist_text: String::new(),
            enable_public_trackers: true,
            max_active_downloads: 5,
            max_active_seeds: 5,
            require_encryption: false,
            bind_interface: String::new(),
            api_auth_token: String::new(),
            update_check_url: String::new(),
            incomplete_dir: String::new(),
            on_complete_action: "none".to_string(),
            write_cache_mb: 128,
        }
    }
}

pub fn default_downloads_dir() -> PathBuf {
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let candidate = PathBuf::from(profile)
            .join("Downloads")
            .join("TurboTorrent");
        return candidate;
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join("Downloads").join("TurboTorrent");
    }
    std::env::temp_dir().join("TurboTorrent")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TorrentState {
    Checking,
    FetchingMetadata,
    Downloading,
    Seeding,
    Paused,
    Queued,
    Error,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AddTorrentRequest {
    pub torrent_path: Option<String>,
    pub torrent_base64: Option<String>,
    pub magnet_uri: Option<String>,
    pub download_dir: Option<String>,
    #[serde(default)]
    pub selected_files: Option<Vec<usize>>,
    #[serde(default)]
    pub file_priorities: Option<Vec<u8>>,
    #[serde(default)]
    pub sequential: bool,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub max_download_kbps: Option<u64>,
    #[serde(default)]
    pub max_upload_kbps: Option<u64>,
    #[serde(default)]
    pub ratio_limit: Option<f64>,
    #[serde(default)]
    pub seeding_time_limit_mins: Option<u64>,
    #[serde(default)]
    pub super_seeding: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewFileEntry {
    pub index: usize,
    pub path: String,
    pub length: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TorrentPreview {
    pub name: String,
    pub info_hash: String,
    pub total_bytes: u64,
    pub files: Vec<PreviewFileEntry>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateTorrentOptions {
    pub sequential: Option<bool>,
    pub selected_files: Option<Vec<usize>>,
    pub file_priorities: Option<Vec<u8>>,
    pub max_download_kbps: Option<u64>,
    pub max_upload_kbps: Option<u64>,
    /// Positive sets limit; `<= 0.0` disables ratio limit.
    pub ratio_limit: Option<f64>,
    /// Positive sets limit; `0` disables seeding time limit.
    pub seeding_time_limit_mins: Option<u64>,
    pub super_seeding: Option<bool>,
    pub category: Option<String>,
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AddTrackerRequest {
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateTorrentRequest {
    pub source_path: String,
    pub output_path: String,
    #[serde(default)]
    pub piece_length: u32,
    #[serde(default = "default_torrent_format")]
    pub format: TorrentFormat,
    #[serde(default)]
    pub trackers: Vec<String>,
    #[serde(default)]
    pub web_seeds: Vec<String>,
    #[serde(default)]
    pub is_private: bool,
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default)]
    pub start_seeding: bool,
}

fn default_torrent_format() -> TorrentFormat {
    TorrentFormat::V1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateTorrentResponse {
    pub output_path: String,
    pub info_hash: String,
    pub name: String,
    pub piece_count: usize,
    pub piece_length: u32,
    pub total_bytes: u64,
    pub torrent: Option<TorrentSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoveStorageRequest {
    pub new_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueActionRequest {
    pub action: String, // "up" | "down" | "top" | "bottom" | "next"
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BulkTorrentRequest {
    pub ids: Vec<String>,
    pub action: String, // "pause" | "resume" | "delete" | "queue_top" | "queue_bottom" | "set_category" | "set_tags"
    #[serde(default)]
    pub delete_files: bool,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategoryConfig {
    pub name: String,
    pub color_hex: String,
    pub download_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeedPoint {
    pub timestamp_ms: u64,
    pub download_bps: u64,
    pub upload_bps: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TorrentSummary {
    pub id: String,
    pub info_hash: String,
    pub name: String,
    pub state: TorrentState,
    pub progress: f64,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub uploaded_bytes: u64,
    pub download_bps: u64,
    pub upload_bps: u64,
    pub peak_download_bps: u64,
    pub seeds_connected: usize,
    pub peers_connected: usize,
    pub seeds_known: u32,
    pub leechers_known: u32,
    #[serde(default)]
    pub completed_known: u32,
    pub eta_seconds: Option<u64>,
    pub ratio: f64,
    pub in_flight_requests: usize,
    pub disk_queue_depth: usize,
    pub endgame: bool,
    pub sequential: bool,
    pub download_dir: String,
    pub added_at_unix: u64,
    pub error_message: Option<String>,
    #[serde(default)]
    pub queue_position: usize,
    #[serde(default)]
    pub max_download_kbps: u64,
    #[serde(default)]
    pub max_upload_kbps: u64,
    #[serde(default)]
    pub ratio_limit: Option<f64>,
    #[serde(default)]
    pub seeding_time_limit_mins: Option<u64>,
    #[serde(default)]
    pub seeded_seconds: u64,
    #[serde(default)]
    pub super_seeding: bool,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileDetail {
    pub index: usize,
    pub path: String,
    pub length: u64,
    pub downloaded_bytes: u64,
    pub progress: f64,
    pub selected: bool,
    #[serde(default = "default_priority")]
    pub priority: u8, // 0 = skip, 1 = normal, 7 = high
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerDetail {
    pub addr: String,
    pub client: String,
    pub download_bps: u64,
    pub upload_bps: u64,
    pub progress: f64,
    pub in_flight: usize,
    pub pipeline_limit: usize,
    pub rtt_ms: u64,
    pub is_seed: bool,
    pub peer_choking: bool,
    pub snubbed: bool,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackerDetail {
    pub url: String,
    pub kind: String,
    pub status: String,
    pub peers_found: usize,
    pub seeders: u32,
    pub leechers: u32,
    #[serde(default)]
    pub completed_downloads: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TorrentDetails {
    pub summary: TorrentSummary,
    pub files: Vec<FileDetail>,
    pub peers: Vec<PeerDetail>,
    pub trackers: Vec<TrackerDetail>,
    pub speed_history: Vec<SpeedPoint>,
    pub disk_queue_depth: usize,
    pub in_flight_requests: usize,
    pub piece_count: usize,
    pub pieces_completed: usize,
    pub piece_length: u32,
    pub dht_nodes: usize,
    #[serde(default)]
    pub piece_states: Vec<u8>,
    #[serde(default)]
    pub magnet_uri: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RssMatchNotification {
    pub id: String,
    pub title: String,
    pub feed_name: String,
    pub torrent_id: String,
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WsSnapshot {
    pub timestamp_ms: u64,
    pub global_download_bps: u64,
    pub global_upload_bps: u64,
    pub global_peak_download_bps: u64,
    pub total_in_flight: usize,
    pub total_disk_queue: usize,
    pub dht_nodes: usize,
    pub listen_port: u16,
    pub nat_status: String,
    pub blocked_ips_count: usize,
    #[serde(default)]
    pub killswitch_active: bool,
    #[serde(default)]
    pub bound_interface_ip: Option<String>,
    #[serde(default)]
    pub queued_count: usize,
    #[serde(default)]
    pub banned_peers_count: usize,
    #[serde(default)]
    pub recent_rss_matches: Vec<RssMatchNotification>,
    pub torrents: Vec<TorrentSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub id: u64,
    pub timestamp_ms: u64,
    pub level: String,
    pub target: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkInterfaceInfo {
    pub name: String,
    pub ip: String,
    pub is_up: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PortCheckRequest {
    #[serde(default)]
    pub external_probe_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortCheckResponse {
    pub listen_port: u16,
    pub local_bound: bool,
    pub nat_status: String,
    pub bind_interface: String,
    pub killswitch_active: bool,
    pub externally_reachable: Option<bool>,
    pub external_ip: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateCheckRequest {
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub current_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCheckResponse {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub download_url: String,
    pub release_notes: String,
    pub checked_url: String,
    #[serde(default)]
    pub asset_name: Option<String>,
    #[serde(default)]
    pub asset_url: Option<String>,
    #[serde(default)]
    pub asset_size: u64,
    #[serde(default)]
    pub sha256_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchProviderKind {
    ArchiveOrg,
    Torznab,
    Rss,
    Json,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchProvider {
    pub id: String,
    pub name: String,
    pub kind: SearchProviderKind,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub builtin: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SearchQueryRequest {
    pub query: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub min_seeders: u32,
    #[serde(default)]
    pub sort_by: String, // "seeders" | "size" | "date"
    #[serde(default)]
    pub provider_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResultItem {
    pub title: String,
    pub magnet_or_torrent: String,
    #[serde(default)]
    pub info_hash: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub seeders: u32,
    #[serde(default)]
    pub leechers: u32,
    pub provider_id: String,
    pub provider_name: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub pub_date: String,
    #[serde(default)]
    pub details_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchProviderError {
    pub provider_id: String,
    pub provider_name: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResponse {
    pub query: String,
    pub results: Vec<SearchResultItem>,
    pub errors: Vec<SearchProviderError>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestProviderResponse {
    pub ok: bool,
    pub message: String,
    pub latency_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PowerActionRequest {
    pub action: String, // "sleep" | "shutdown"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedIndexer {
    pub name: String,
    pub kind: SearchProviderKind,
    pub url: String,
    pub port: u16,
    pub reachable: bool,
    pub hint: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImportProvidersRequest {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub json_text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportProvidersResponse {
    pub imported: usize,
    pub providers: Vec<SearchProvider>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportProvidersRequest {
    pub path: String,
}

/// Dynamic Adaptive Pipelining controller (scales 8 -> 1024 16 KiB blocks in flight per peer).
#[derive(Debug, Clone)]
pub struct AdaptivePipeline {
    current_limit: usize,
    peer_max_reqq: usize,
    ewma_rtt_ms: f64,
    ewma_rate_bps: f64,
    bytes_in_window: u64,
    window_start: Instant,
}

impl Default for AdaptivePipeline {
    fn default() -> Self {
        Self::new()
    }
}

impl AdaptivePipeline {
    pub fn new() -> Self {
        Self {
            current_limit: 64,
            peer_max_reqq: MAX_PIPELINE_DEPTH,
            ewma_rtt_ms: 60.0,
            ewma_rate_bps: 0.0,
            bytes_in_window: 0,
            window_start: Instant::now(),
        }
    }

    pub fn set_peer_reqq(&mut self, reqq: usize) {
        self.peer_max_reqq = reqq.clamp(MIN_PIPELINE_DEPTH, MAX_PIPELINE_DEPTH);
        self.current_limit = self.current_limit.min(self.peer_max_reqq);
    }

    pub fn limit(&self) -> usize {
        self.current_limit
    }

    pub fn rtt_ms(&self) -> u64 {
        self.ewma_rtt_ms.round() as u64
    }

    pub fn rate_bps(&self) -> u64 {
        self.ewma_rate_bps.round() as u64
    }

    pub fn on_block_received(&mut self, block_len: usize, sample_rtt: Duration) {
        let rtt_ms = (sample_rtt.as_secs_f64() * 1000.0).clamp(1.0, 10_000.0);
        self.ewma_rtt_ms = 0.8 * self.ewma_rtt_ms + 0.2 * rtt_ms;
        self.bytes_in_window += block_len as u64;

        let elapsed = self.window_start.elapsed().as_secs_f64();
        if elapsed >= 0.08 {
            let inst_bps = (self.bytes_in_window as f64) / elapsed;
            if self.ewma_rate_bps < 1.0 {
                self.ewma_rate_bps = inst_bps;
            } else {
                self.ewma_rate_bps = 0.6 * self.ewma_rate_bps + 0.4 * inst_bps;
            }
            self.bytes_in_window = 0;
            self.window_start = Instant::now();
            self.recompute_depth();
        } else if self.current_limit < self.peer_max_reqq.min(256) && rtt_ms < 120.0 {
            self.current_limit = (self.current_limit + 16).min(self.peer_max_reqq);
        }
    }

    pub fn on_snub_or_choke(&mut self) {
        self.ewma_rate_bps *= 0.25;
        self.current_limit = MIN_PIPELINE_DEPTH;
        self.bytes_in_window = 0;
        self.window_start = Instant::now();
    }

    pub fn decay_idle(&mut self) {
        let elapsed = self.window_start.elapsed().as_secs_f64();
        if elapsed >= 1.0 && self.bytes_in_window == 0 {
            self.ewma_rate_bps *= 0.5;
            if self.ewma_rate_bps < 4096.0 {
                self.ewma_rate_bps = 0.0;
                self.current_limit = MIN_PIPELINE_DEPTH;
            }
            self.window_start = Instant::now();
        }
    }

    fn recompute_depth(&mut self) {
        let rtt_sec = (self.ewma_rtt_ms / 1000.0).clamp(0.015, 1.5);
        let effective_window = (rtt_sec * 8.0).max(0.75);
        let desired_bytes = self.ewma_rate_bps * effective_window;
        let desired_blocks = (desired_bytes / (BLOCK_SIZE as f64)).ceil() as usize + 32;
        let max_cap = self.peer_max_reqq.min(MAX_PIPELINE_DEPTH);
        self.current_limit = desired_blocks.clamp(MIN_PIPELINE_DEPTH, max_cap);
    }
}
