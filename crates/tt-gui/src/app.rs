use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui::*;
use tt_engine::{
    list_logs, AddTorrentRequest, CategoryConfig, CreateTorrentRequest, DetectedIndexer,
    EngineConfig, LogEntry, NetworkInterfaceInfo, PortCheckResponse, RssState, SearchProvider,
    SearchResponse, TestProviderResponse, TorrentDetails, TorrentPreview, TorrentState,
    TorrentSummary, UpdateCheckResponse, WsSnapshot,
};
use tt_proto::TorrentFormat;

use crate::backend::{Cmd, EngineBridge, Evt, UpdateInstallStage};
use crate::theme::*;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Screen {
    Transfers,
    Details(String),
    Search,
    Rss,
    Diagnostics,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    All,
    Downloading,
    Completed,
    Paused,
    Queued,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DetailTab {
    Overview,
    Files,
    Limits,
    TrackersPeers,
}

pub struct AddModal {
    pub magnet_or_path: String,
    pub download_dir: String,
    pub category: String,
    pub sequential: bool,
    pub preview: Option<TorrentPreview>,
    pub selected_files: HashSet<usize>,
    pub loading_preview: bool,
    pub error: Option<String>,
}

pub struct CreateModal {
    pub source_path: String,
    pub output_path: String,
    pub piece_length_kb: usize,
    pub trackers_text: String,
    pub web_seeds_text: String,
    pub comment: String,
    pub is_private: bool,
    pub start_seeding: bool,
    pub v2_hybrid: bool,
}

pub struct DeleteModal {
    pub ids: Vec<String>,
    pub title: String,
    pub delete_files: bool,
}

pub struct MoveModal {
    pub id: String,
    pub new_dir: String,
}

pub struct TrackerModal {
    pub id: String,
    pub url: String,
}

pub enum Popup {
    Add(AddModal),
    Create(CreateModal),
    Delete(DeleteModal),
    Move(MoveModal),
    AddTracker(TrackerModal),
    UpdateResult(UpdateCheckResponse),
}

pub struct TurboApp {
    pub bridge: Option<EngineBridge>,
    pub logo: TextureHandle,
    pub lang: Lang,
    pub screen: Screen,
    pub filter: Filter,
    pub category_filter: Option<String>,
    pub search_text: String,
    pub selected_ids: HashSet<String>,
    pub eco_mode: bool,
    pub show_chart: bool,

    // Stan silnika
    pub engine_ready: bool,
    pub startup_error: Option<String>,
    pub listen_port: u16,
    pub dht_nodes: usize,
    pub nat_status: String,
    pub blocked_ips: usize,
    pub banned_peers: usize,
    pub killswitch_active: bool,
    pub bound_ip: Option<String>,
    pub global_dl_bps: u64,
    pub global_ul_bps: u64,
    pub global_peak_dl_bps: u64,
    pub speed_history: VecDeque<(u64, u64)>,
    pub torrents: Vec<TorrentSummary>,

    // Szczegóły wybranego torrenta
    pub detail_tab: DetailTab,
    pub details: Option<TorrentDetails>,
    pub file_priorities_draft: Vec<u8>,
    pub limit_dl_draft: String,
    pub limit_ul_draft: String,
    pub limit_ratio_draft: String,
    pub limit_time_draft: String,
    pub limit_seq_draft: bool,
    pub limit_super_draft: bool,
    pub details_synced_id: Option<String>,

    // Konfiguracja i kategorie
    pub config: EngineConfig,
    pub config_draft: EngineConfig,
    pub cfg_port: String,
    pub cfg_max_peers: String,
    pub cfg_dl: String,
    pub cfg_ul: String,
    pub cfg_act_dl: String,
    pub cfg_act_ul: String,
    pub cfg_cache: String,
    pub cfg_sched_start: String,
    pub cfg_sched_end: String,
    pub cfg_sched_dl: String,
    pub cfg_sched_ul: String,
    pub cfg_autostart: bool,
    pub latest_update: Option<UpdateCheckResponse>,
    pub update_install: Option<UpdateInstallStage>,
    pub relaunch_exe: Option<PathBuf>,
    pub categories: Vec<CategoryConfig>,
    pub new_cat_name: String,
    pub new_cat_color: String,
    pub new_cat_dir: String,
    pub interfaces: Vec<NetworkInterfaceInfo>,

    // Wyszukiwarka
    pub search_query: String,
    pub search_min_seeders: String,
    pub search_sort: usize, // 0=seeders, 1=size, 2=date
    pub search_busy: bool,
    pub search_result: Option<SearchResponse>,
    pub providers: Vec<SearchProvider>,
    pub show_providers: bool,
    pub detected_indexers: Vec<DetectedIndexer>,
    pub provider_tests: std::collections::HashMap<String, TestProviderResponse>,
    pub new_prov_name: String,
    pub new_prov_url: String,
    pub new_prov_key: String,
    pub new_prov_kind: usize,

    // RSS
    pub rss: RssState,
    pub new_feed_url: String,
    pub new_feed_name: String,
    pub new_rule_name: String,
    pub new_rule_contains: String,
    pub new_rule_regex: String,
    pub new_rule_not: String,
    pub new_rule_cat: String,

    // Logi / diagnostyka
    pub logs: Vec<LogEntry>,
    pub last_log_id: u64,
    pub log_filter: String,
    pub log_level: usize, // 0=ALL, 1=INFO, 2=WARN, 3=ERROR
    pub port_check: Option<PortCheckResponse>,

    // UI chrome & animacje
    pub popup: Option<Popup>,
    pub toast: Option<(Instant, String, bool)>,
    pub pending_inputs: VecDeque<String>,
    pub preview_id: u64,
    splash_start: Option<Instant>,
    splash_done: bool,
    chrome_applied: bool,
    closing: bool,
    live_ui: bool,
    last_ui: Option<UiState>,
    config_dir_arg: Option<PathBuf>,
    last_log_poll: Instant,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct UiState {
    pub width: f32,
    pub height: f32,
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub show_chart: bool,
}

pub fn load_ui_state(cfg_dir: &std::path::Path) -> Option<UiState> {
    let raw = std::fs::read(cfg_dir.join("ui_state.json")).ok()?;
    let st: UiState = serde_json::from_slice(&raw).ok()?;
    if st.width < 960.0 || st.height < 640.0 || st.width > 10000.0 || st.height > 10000.0 {
        return None;
    }
    Some(st)
}

pub fn save_ui_state(cfg_dir: &std::path::Path, st: &UiState) {
    if st.width < 960.0 || st.height < 640.0 {
        return;
    }
    if std::fs::create_dir_all(cfg_dir).is_ok() {
        if let Ok(json) = serde_json::to_vec(st) {
            let _ = std::fs::write(cfg_dir.join("ui_state.json"), json);
        }
    }
}

impl TurboApp {
    pub fn new_live(ctx: &Context, config_dir: Option<PathBuf>, open_inputs: Vec<String>) -> Self {
        let mut app = Self::new_headless(ctx);
        app.live_ui = true;
        app.config_dir_arg = config_dir.clone();
        app.queue_inputs(open_inputs);
        app.splash_start = None;
        app.splash_done = false;
        let c = ctx.clone();
        let bridge = EngineBridge::spawn(config_dir, move || c.request_repaint());
        app.bridge = Some(bridge);
        app
    }

    pub fn new_headless(ctx: &Context) -> Self {
        setup(ctx);
        Self {
            bridge: None,
            logo: load_icon_texture(ctx),
            lang: Lang::Pl,
            screen: Screen::Transfers,
            filter: Filter::All,
            category_filter: None,
            search_text: String::new(),
            selected_ids: HashSet::new(),
            eco_mode: false,
            show_chart: false,

            engine_ready: false,
            startup_error: None,
            listen_port: 51413,
            dht_nodes: 0,
            nat_status: "unknown".into(),
            blocked_ips: 0,
            banned_peers: 0,
            killswitch_active: false,
            bound_ip: None,
            global_dl_bps: 0,
            global_ul_bps: 0,
            global_peak_dl_bps: 0,
            speed_history: VecDeque::with_capacity(120),
            torrents: Vec::new(),

            detail_tab: DetailTab::Overview,
            details: None,
            file_priorities_draft: Vec::new(),
            limit_dl_draft: "0".into(),
            limit_ul_draft: "0".into(),
            limit_ratio_draft: "0".into(),
            limit_time_draft: "0".into(),
            limit_seq_draft: false,
            limit_super_draft: false,
            details_synced_id: None,

            config: EngineConfig::default(),
            config_draft: EngineConfig::default(),
            cfg_port: "51413".into(),
            cfg_max_peers: "800".into(),
            cfg_dl: "0".into(),
            cfg_ul: "0".into(),
            cfg_act_dl: "5".into(),
            cfg_act_ul: "5".into(),
            cfg_cache: "128".into(),
            cfg_sched_start: "8".into(),
            cfg_sched_end: "22".into(),
            cfg_sched_dl: "0".into(),
            cfg_sched_ul: "0".into(),
            cfg_autostart: false,
            latest_update: None,
            update_install: None,
            relaunch_exe: None,
            categories: Vec::new(),
            new_cat_name: String::new(),
            new_cat_color: "#2F6BFF".into(),
            new_cat_dir: String::new(),
            interfaces: Vec::new(),

            search_query: String::new(),
            search_min_seeders: "0".into(),
            search_sort: 0,
            search_busy: false,
            search_result: None,
            providers: Vec::new(),
            show_providers: false,
            detected_indexers: Vec::new(),
            provider_tests: Default::default(),
            new_prov_name: String::new(),
            new_prov_url: String::new(),
            new_prov_key: String::new(),
            new_prov_kind: 1,

            rss: RssState::default(),
            new_feed_url: String::new(),
            new_feed_name: String::new(),
            new_rule_name: String::new(),
            new_rule_contains: String::new(),
            new_rule_regex: String::new(),
            new_rule_not: String::new(),
            new_rule_cat: String::new(),

            logs: Vec::new(),
            last_log_id: 0,
            log_filter: String::new(),
            log_level: 0,
            port_check: None,

            popup: None,
            toast: None,
            pending_inputs: VecDeque::new(),
            preview_id: 0,
            splash_start: None,
            splash_done: true,
            chrome_applied: false,
            closing: false,
            live_ui: false,
            last_ui: None,
            config_dir_arg: None,
            last_log_poll: Instant::now(),
        }
    }

    pub fn send(&self, cmd: Cmd) {
        if let Some(b) = &self.bridge {
            b.send(cmd);
        }
    }

    pub fn notify(&mut self, msg: impl Into<String>, is_err: bool) {
        self.toast = Some((Instant::now(), msg.into(), is_err));
    }

    pub fn open_screen(&mut self, next: Screen) {
        if let Screen::Details(ref id) = next {
            self.send(Cmd::SetSelectedDetails(Some(id.clone())));
            self.detail_tab = DetailTab::Overview;
            self.details_synced_id = None;
        } else if matches!(self.screen, Screen::Details(_)) {
            self.send(Cmd::SetSelectedDetails(None));
        }
        if matches!(next, Screen::Settings) {
            self.config_draft = self.config.clone();
            self.sync_cfg_buffers();
            self.cfg_autostart = crate::win_chrome::is_autostart_enabled();
            self.send(Cmd::ListInterfaces);
        }
        self.screen = next;
    }

    pub fn sync_cfg_buffers(&mut self) {
        self.cfg_port = self.config_draft.listen_port.to_string();
        self.cfg_max_peers = self.config_draft.max_peers_per_torrent.to_string();
        self.cfg_dl = self.config_draft.max_download_kbps.to_string();
        self.cfg_ul = self.config_draft.max_upload_kbps.to_string();
        self.cfg_act_dl = self.config_draft.max_active_downloads.to_string();
        self.cfg_act_ul = self.config_draft.max_active_seeds.to_string();
        self.cfg_cache = self.config_draft.write_cache_mb.to_string();
        self.cfg_sched_start = self.config_draft.scheduler_start_hour.to_string();
        self.cfg_sched_end = self.config_draft.scheduler_end_hour.to_string();
        self.cfg_sched_dl = self.config_draft.scheduler_dl_kbps.to_string();
        self.cfg_sched_ul = self.config_draft.scheduler_ul_kbps.to_string();
    }

    pub fn commit_cfg_buffers(&mut self) {
        if let Ok(v) = self.cfg_port.trim().parse() {
            self.config_draft.listen_port = v;
        }
        if let Ok(v) = self.cfg_max_peers.trim().parse() {
            self.config_draft.max_peers_per_torrent = v;
        }
        if let Ok(v) = self.cfg_dl.trim().parse() {
            self.config_draft.max_download_kbps = v;
        }
        if let Ok(v) = self.cfg_ul.trim().parse() {
            self.config_draft.max_upload_kbps = v;
        }
        if let Ok(v) = self.cfg_act_dl.trim().parse() {
            self.config_draft.max_active_downloads = v;
        }
        if let Ok(v) = self.cfg_act_ul.trim().parse() {
            self.config_draft.max_active_seeds = v;
        }
        if let Ok(v) = self.cfg_cache.trim().parse() {
            self.config_draft.write_cache_mb = v;
        }
        if let Ok(v) = self.cfg_sched_start.trim().parse::<u8>() {
            self.config_draft.scheduler_start_hour = v.min(23);
        }
        if let Ok(v) = self.cfg_sched_end.trim().parse::<u8>() {
            self.config_draft.scheduler_end_hour = v.min(23);
        }
        if let Ok(v) = self.cfg_sched_dl.trim().parse() {
            self.config_draft.scheduler_dl_kbps = v;
        }
        if let Ok(v) = self.cfg_sched_ul.trim().parse() {
            self.config_draft.scheduler_ul_kbps = v;
        }
    }

    pub(crate) fn queue_inputs(&mut self, inputs: impl IntoIterator<Item = String>) {
        let mut seen: HashSet<String> = self.pending_inputs.iter().cloned().collect();
        if let Some(Popup::Add(m)) = &self.popup {
            seen.insert(m.magnet_or_path.trim().to_owned());
        }
        for item in inputs {
            let item = item.trim();
            if !item.is_empty() && seen.insert(item.to_owned()) {
                self.pending_inputs.push_back(item.to_owned());
            }
        }
    }

    pub(crate) fn next_input(&mut self) {
        if self.engine_ready && self.popup.is_none() && !self.closing {
            if let Some(input) = self.pending_inputs.pop_front() {
                self.open_add_modal(input);
            }
        }
    }

    pub fn open_add_modal(&mut self, initial: String) {
        self.preview_id = self.preview_id.wrapping_add(1);
        let dir = self.config.download_dir.clone();
        self.popup = Some(Popup::Add(AddModal {
            magnet_or_path: initial,
            download_dir: dir,
            category: String::new(),
            sequential: false,
            preview: None,
            selected_files: HashSet::new(),
            loading_preview: false,
            error: None,
        }));
    }

    pub fn open_create_modal(&mut self) {
        self.popup = Some(Popup::Create(CreateModal {
            source_path: String::new(),
            output_path: String::new(),
            piece_length_kb: 0,
            trackers_text: String::new(),
            web_seeds_text: String::new(),
            comment: String::new(),
            is_private: false,
            start_seeding: true,
            v2_hybrid: false,
        }));
    }

    pub fn toggle_eco_mode(&mut self) {
        self.eco_mode = !self.eco_mode;
        let mut cfg = self.config.clone();
        if self.eco_mode {
            cfg.max_download_kbps = 2048;
            cfg.max_upload_kbps = 512;
        } else {
            cfg.max_download_kbps = 0;
            cfg.max_upload_kbps = 0;
        }
        self.send(Cmd::UpdateConfig(cfg));
    }

    pub fn section_label(&self) -> &str {
        let l = self.lang;
        match &self.screen {
            Screen::Transfers => l.tr("Transfery", "Transfers"),
            Screen::Details(_) => l.tr("Szczegóły", "Details"),
            Screen::Search => l.tr("Szukaj", "Search"),
            Screen::Rss => "RSS",
            Screen::Diagnostics => l.tr("Logi", "Logs"),
            Screen::Settings => l.tr("Konfiguracja", "Config"),
        }
    }

    pub fn filtered_torrents(&self) -> Vec<&TorrentSummary> {
        let q = self.search_text.trim().to_ascii_lowercase();
        self.torrents
            .iter()
            .filter(|t| match self.filter {
                Filter::All => true,
                Filter::Downloading => matches!(
                    t.state,
                    TorrentState::Downloading
                        | TorrentState::FetchingMetadata
                        | TorrentState::Checking
                ),
                Filter::Completed => t.progress >= 0.9999 || t.state == TorrentState::Seeding,
                Filter::Paused => t.state == TorrentState::Paused,
                Filter::Queued => t.state == TorrentState::Queued,
            })
            .filter(|t| {
                if let Some(ref cat) = self.category_filter {
                    t.category.eq_ignore_ascii_case(cat)
                } else {
                    true
                }
            })
            .filter(|t| {
                if q.is_empty() {
                    true
                } else {
                    t.name.to_ascii_lowercase().contains(&q)
                        || t.info_hash.to_ascii_lowercase().contains(&q)
                }
            })
            .collect()
    }

    pub fn count_for(&self, f: Filter) -> usize {
        self.torrents
            .iter()
            .filter(|t| match f {
                Filter::All => true,
                Filter::Downloading => matches!(
                    t.state,
                    TorrentState::Downloading
                        | TorrentState::FetchingMetadata
                        | TorrentState::Checking
                ),
                Filter::Completed => t.progress >= 0.9999 || t.state == TorrentState::Seeding,
                Filter::Paused => t.state == TorrentState::Paused,
                Filter::Queued => t.state == TorrentState::Queued,
            })
            .count()
    }

    fn apply_snapshot(&mut self, s: WsSnapshot) {
        self.global_dl_bps = s.global_download_bps;
        self.global_ul_bps = s.global_upload_bps;
        self.global_peak_dl_bps = s.global_peak_download_bps;
        self.dht_nodes = s.dht_nodes;
        self.listen_port = s.listen_port;
        self.nat_status = s.nat_status;
        self.blocked_ips = s.blocked_ips_count;
        self.banned_peers = s.banned_peers_count;
        self.killswitch_active = s.killswitch_active;
        self.bound_ip = s.bound_interface_ip;
        self.torrents = s.torrents;
        let ids: HashSet<&str> = self.torrents.iter().map(|t| t.id.as_str()).collect();
        self.selected_ids.retain(|id| ids.contains(id.as_str()));

        self.speed_history
            .push_back((s.global_download_bps, s.global_upload_bps));
        while self.speed_history.len() > 120 {
            self.speed_history.pop_front();
        }
    }

    fn poll_events(&mut self, ctx: &Context) {
        let mut evts = Vec::new();
        if let Some(b) = &self.bridge {
            while let Some(e) = b.try_recv() {
                evts.push(e);
            }
        }
        for e in evts {
            match e {
                Evt::Ready(r) => {
                    self.engine_ready = true;
                    self.startup_error = None;
                    self.listen_port = r.listen_port;
                    self.config = r.config.clone();
                    self.config_draft = r.config;
                    self.sync_cfg_buffers();
                    self.cfg_autostart = crate::win_chrome::is_autostart_enabled();
                    self.categories = r.categories;
                    self.rss = r.rss;
                    self.providers = r.providers;
                    self.interfaces = r.interfaces;
                    if self.splash_start.is_none() {
                        self.splash_start = Some(Instant::now());
                    }
                    self.send(Cmd::CheckUpdate(self.config.update_check_url.clone(), true));
                }
                Evt::StartupError(err) => {
                    self.startup_error = Some(err);
                }
                Evt::Snapshot(snap) => self.apply_snapshot(*snap),
                Evt::Details(det) => {
                    if self.details_synced_id.as_deref() != Some(det.summary.id.as_str()) {
                        self.details_synced_id = Some(det.summary.id.clone());
                        self.file_priorities_draft = det.files.iter().map(|f| f.priority).collect();
                        self.limit_dl_draft = det.summary.max_download_kbps.to_string();
                        self.limit_ul_draft = det.summary.max_upload_kbps.to_string();
                        self.limit_ratio_draft = det
                            .summary
                            .ratio_limit
                            .map(|v| format!("{v:.2}"))
                            .unwrap_or_else(|| "0".into());
                        self.limit_time_draft = det
                            .summary
                            .seeding_time_limit_mins
                            .map(|v| v.to_string())
                            .unwrap_or_else(|| "0".into());
                        self.limit_seq_draft = det.summary.sequential;
                        self.limit_super_draft = det.summary.super_seeding;
                    }
                    self.details = Some(*det);
                }
                Evt::Preview(id, pv) => {
                    if id != self.preview_id {
                        continue;
                    }
                    if let Some(Popup::Add(m)) = &mut self.popup {
                        m.loading_preview = false;
                        m.error = None;
                        m.selected_files = pv.files.iter().map(|f| f.index).collect();
                        m.preview = Some(*pv);
                    }
                }
                Evt::PreviewError(id, err) => {
                    if id != self.preview_id {
                        continue;
                    }
                    if let Some(Popup::Add(m)) = &mut self.popup {
                        m.loading_preview = false;
                        m.error = Some(err);
                    }
                }
                Evt::Created => {
                    if matches!(self.popup, Some(Popup::Create(_))) {
                        self.popup = None;
                    }
                }
                Evt::Config(cfg) => {
                    self.config = *cfg.clone();
                    self.config_draft = *cfg;
                    self.sync_cfg_buffers();
                }
                Evt::Categories(cats) => self.categories = cats,
                Evt::Rss(rss) => self.rss = *rss,
                Evt::Providers(p) => self.providers = p,
                Evt::SearchDone(res) => {
                    self.search_busy = false;
                    self.search_result = Some(*res);
                }
                Evt::ProviderTested(id, res) => {
                    self.provider_tests.insert(id, res);
                }
                Evt::DetectedIndexers(list) => {
                    self.detected_indexers = list;
                }
                Evt::PortChecked(res) => {
                    self.port_check = Some(res);
                }
                Evt::Interfaces(list) => {
                    self.interfaces = list;
                }
                Evt::UpdateChecked(u, silent) => {
                    if u.update_available {
                        self.latest_update = Some(u.clone());
                        if silent {
                            self.notify(
                                format!(
                                    "{}: {}",
                                    self.lang.tr("Dostępna nowa wersja", "Update available"),
                                    u.latest_version
                                ),
                                false,
                            );
                        }
                    }
                    if !silent {
                        self.popup = Some(Popup::UpdateResult(u));
                    }
                }
                Evt::UpdateInstallProgress(stage) => {
                    if let UpdateInstallStage::ReadyToRestart(exe) = stage {
                        self.relaunch_exe = Some(exe);
                        self.closing = true;
                        self.send(Cmd::Shutdown);
                    } else {
                        self.update_install = Some(stage);
                    }
                }
                Evt::Toast(msg, err) => self.notify(msg, err),
                Evt::ShutdownDone => {
                    if let Some(exe) = self.relaunch_exe.take() {
                        let _ = crate::win_chrome::spawn_exe(&exe);
                    }
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }

        if self.last_log_poll.elapsed() > Duration::from_millis(650) {
            self.last_log_poll = Instant::now();
            let newer = list_logs(if self.last_log_id == 0 {
                None
            } else {
                Some(self.last_log_id)
            });
            for entry in newer {
                self.last_log_id = self.last_log_id.max(entry.id);
                self.logs.push(entry);
            }
            if self.logs.len() > 1500 {
                let drop_n = self.logs.len() - 1500;
                self.logs.drain(0..drop_n);
            }
        }
    }

    pub fn build_add_request(m: &AddModal) -> AddTorrentRequest {
        let raw = m.magnet_or_path.trim().to_string();
        let is_magnet = raw.to_ascii_lowercase().starts_with("magnet:");
        let selected = m.preview.as_ref().map(|_| {
            let mut v: Vec<usize> = m.selected_files.iter().copied().collect();
            v.sort_unstable();
            v
        });
        AddTorrentRequest {
            torrent_path: (!is_magnet).then_some(raw.clone()),
            magnet_uri: is_magnet.then_some(raw),
            download_dir: (!m.download_dir.trim().is_empty())
                .then_some(m.download_dir.trim().to_string()),
            selected_files: selected,
            sequential: m.sequential,
            category: (!m.category.trim().is_empty()).then_some(m.category.trim().to_string()),
            ..Default::default()
        }
    }

    pub fn build_create_request(m: &CreateModal) -> CreateTorrentRequest {
        let trackers = m
            .trackers_text
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        let web_seeds = m
            .web_seeds_text
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        CreateTorrentRequest {
            source_path: m.source_path.trim().to_string(),
            output_path: m.output_path.trim().to_string(),
            piece_length: (m.piece_length_kb * 1024) as u32,
            format: if m.v2_hybrid {
                TorrentFormat::Hybrid
            } else {
                TorrentFormat::V1
            },
            trackers,
            web_seeds,
            is_private: m.is_private,
            comment: (!m.comment.trim().is_empty()).then_some(m.comment.trim().to_string()),
            start_seeding: m.start_seeding,
        }
    }

    pub fn frame(&mut self, ctx: &Context) {
        #[cfg(not(test))]
        if !self.chrome_applied {
            self.chrome_applied = crate::win_chrome::apply_window_style();
        }

        self.poll_events(ctx);

        if ctx.input(|i| i.viewport().close_requested()) && !self.closing && self.bridge.is_some() {
            self.closing = true;
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.send(Cmd::Shutdown);
        }

        let dropped = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.as_ref())
                .filter(|p| {
                    p.extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("torrent"))
                })
                .map(|p| p.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        });
        if !dropped.is_empty() {
            self.queue_inputs(dropped);
        }
        if self.screen == Screen::Transfers && self.popup.is_none() && !ctx.wants_keyboard_input() {
            let links = ctx.input(|i| {
                i.events
                    .iter()
                    .filter_map(|event| match event {
                        Event::Paste(text) => Some(text.as_str()),
                        _ => None,
                    })
                    .flat_map(str::lines)
                    .map(str::trim)
                    .filter(|line| tt_proto::MagnetUri::parse(line).is_ok())
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            });
            if !links.is_empty() {
                self.queue_inputs(links);
            }
        }
        self.next_input();

        if ctx.input(|i| i.key_pressed(Key::Escape))
            && self.popup.is_some()
            && !self.update_install.as_ref().is_some_and(|s| s.is_busy())
        {
            if matches!(self.popup, Some(Popup::Add(_))) {
                self.pending_inputs.clear();
            }
            self.update_install = None;
            self.popup = None;
        }

        CentralPanel::default()
            .frame(Frame::new().fill(BG))
            .show(ctx, |ui| {
                let full = ui.max_rect();
                ui.painter().rect_filled(full, 0, BG);

                draw_bubbles(
                    ui.painter(),
                    rc(
                        full.left(),
                        full.top(),
                        full.width(),
                        full.height() - STATUS_H,
                    ),
                );
                let section = self.section_label().to_owned();
                let update_badge = self
                    .latest_update
                    .as_ref()
                    .map(|u| u.latest_version.as_str());
                let badge_clicked = window_bar(
                    ui,
                    rc(full.left(), full.top(), full.width(), WIN_BAR_H),
                    &self.logo,
                    &section,
                    self.lang,
                    update_badge,
                );
                if badge_clicked {
                    if let Some(info) = self.latest_update.clone() {
                        self.popup = Some(Popup::UpdateResult(info));
                    } else {
                        self.send(Cmd::CheckUpdate(
                            self.config.update_check_url.clone(),
                            false,
                        ));
                    }
                }

                let body = rc(
                    full.left(),
                    full.top() + WIN_BAR_H,
                    full.width(),
                    (full.height() - WIN_BAR_H - STATUS_H).max(100.0),
                );
                crate::views::render_main(self, ui, body);

                crate::views::render_status_bar(
                    self,
                    ui,
                    rc(
                        full.left(),
                        full.bottom() - STATUS_H,
                        full.width(),
                        STATUS_H,
                    ),
                );

                if self.popup.is_none() {
                    Self::resize_handles(ui);
                }
            });

        // Upuszczanie pliku overlay
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let p = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("tt-drop")));
            let r = ctx.screen_rect();
            p.rect_filled(r, 0, Color32::from_black_alpha(196));
            p.rect_stroke(
                r.shrink(16.0),
                16,
                Stroke::new(2.0_f32, PRIMARY),
                StrokeKind::Inside,
            );
            center_tx(
                &p,
                r.center(),
                self.lang
                    .tr("Upuść plik .torrent tutaj", "Drop a .torrent file here"),
                24.0,
                true,
                FG,
            );
        }

        // Powiadomienie toast
        if let Some((t, msg, is_err)) = self.toast.clone() {
            let age = t.elapsed();
            if age < Duration::from_secs(3) {
                let p = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("tt-toast")));
                let w = p.layout_no_wrap(msg.clone(), font(13.0, true), FG).size().x + 40.0;
                let r = Rect::from_center_size(
                    ctx.screen_rect().center_bottom() - vec2(0.0, STATUS_H + 34.0),
                    vec2(w, 40.0),
                );
                card(
                    &p,
                    r,
                    12,
                    if is_err { col(0x3D1418) } else { ACTIVE },
                    if is_err { RED } else { PRIMARY },
                );
                center_tx(
                    &p,
                    r.center(),
                    &msg,
                    13.0,
                    true,
                    if is_err { RED } else { FG },
                );
                ctx.request_repaint_after(Duration::from_secs(3) - age);
            } else {
                self.toast = None;
            }
        }

        crate::views::render_modals(self, ctx);
        self.draw_splash_curtain(ctx);

        if self.bridge.is_some() && !self.splash_done {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if self.bridge.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn resize_handles(ui: &mut Ui) {
        let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
        if maximized {
            return;
        }
        let r = ui.ctx().screen_rect();
        let e = 5.0;
        let c = 12.0;
        let zones = [
            (
                "tt-rs-nw",
                rc(r.left(), r.top(), c, c),
                ResizeDirection::NorthWest,
                CursorIcon::ResizeNwSe,
            ),
            (
                "tt-rs-ne",
                rc(r.right() - c, r.top(), c, c),
                ResizeDirection::NorthEast,
                CursorIcon::ResizeNeSw,
            ),
            (
                "tt-rs-sw",
                rc(r.left(), r.bottom() - c, c, c),
                ResizeDirection::SouthWest,
                CursorIcon::ResizeNeSw,
            ),
            (
                "tt-rs-se",
                rc(r.right() - c, r.bottom() - c, c, c),
                ResizeDirection::SouthEast,
                CursorIcon::ResizeNwSe,
            ),
            (
                "tt-rs-n",
                rc(r.left() + c, r.top(), (r.width() - 2.0 * c).max(0.0), e),
                ResizeDirection::North,
                CursorIcon::ResizeVertical,
            ),
            (
                "tt-rs-s",
                rc(
                    r.left() + c,
                    r.bottom() - e,
                    (r.width() - 2.0 * c).max(0.0),
                    e,
                ),
                ResizeDirection::South,
                CursorIcon::ResizeVertical,
            ),
            (
                "tt-rs-w",
                rc(r.left(), r.top() + c, e, (r.height() - 2.0 * c).max(0.0)),
                ResizeDirection::West,
                CursorIcon::ResizeHorizontal,
            ),
            (
                "tt-rs-e",
                rc(
                    r.right() - e,
                    r.top() + c,
                    e,
                    (r.height() - 2.0 * c).max(0.0),
                ),
                ResizeDirection::East,
                CursorIcon::ResizeHorizontal,
            ),
        ];
        for (id, zr, dir, cur) in zones {
            let resp = ui
                .interact(zr, Id::new(id), Sense::drag())
                .on_hover_cursor(cur);
            if resp.drag_started_by(PointerButton::Primary) {
                ui.ctx()
                    .send_viewport_cmd(ViewportCommand::BeginResize(dir));
            }
        }
    }

    fn draw_splash_curtain(&mut self, ctx: &Context) {
        if self.splash_done {
            return;
        }
        let r = ctx.screen_rect();
        let (w, h) = (r.width(), r.height());
        let diameter = (w * w + h * h).sqrt() + 8.0;
        let radius = diameter * 0.5;
        let travel = (diameter + w) * 0.5 + 4.0;
        let p = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("tt-splash")));
        let p = p.with_clip_rect(r);

        let eased = if let Some(start) = self.splash_start {
            const SETTLE_S: f32 = 0.14;
            const SLIDE_S: f32 = 0.95;
            let elapsed = start.elapsed().as_secs_f32();
            if elapsed >= SETTLE_S + SLIDE_S {
                self.splash_done = true;
                return;
            }
            let u = ((elapsed - SETTLE_S) / SLIDE_S).clamp(0.0, 1.0);
            if u < 0.5 {
                4.0 * u * u * u
            } else {
                1.0 - (-2.0 * u + 2.0).powi(3) / 2.0
            }
        } else {
            0.0
        };

        let cy = r.center().y;
        let cx = r.center().x;
        p.circle_filled(pos2(cx - travel * eased, cy), radius, CURTAIN);
        p.circle_filled(pos2(cx + travel * eased, cy), radius, CURTAIN);

        if let Some(err) = self.startup_error.clone() {
            let mut retry = false;
            Area::new(Id::new("tt-splash-err"))
                .order(Order::Foreground)
                .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    Frame::new()
                        .fill(TILE)
                        .stroke(Stroke::new(1.5_f32, RED))
                        .corner_radius(16)
                        .inner_margin(24)
                        .show(ui, |ui| {
                            ui.set_width(420.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new(self.lang.tr(
                                        "Nie udało się uruchomić silnika",
                                        "Failed to start engine",
                                    ))
                                    .font(font(17.0, true))
                                    .color(FG),
                                );
                                ui.add_space(8.0);
                                ui.label(RichText::new(&err).size(12.5).color(MUTE));
                                ui.add_space(16.0);
                                let br = ui.allocate_space(vec2(180.0, 36.0)).1;
                                if button(
                                    ui,
                                    br,
                                    "tt-splash-retry",
                                    self.lang.tr("Spróbuj ponownie", "Retry"),
                                    "refresh",
                                    true,
                                )
                                .clicked()
                                {
                                    retry = true;
                                }
                            });
                        });
                });
            if retry {
                self.startup_error = None;
                let c = ctx.clone();
                self.bridge = Some(EngineBridge::spawn(
                    self.config_dir_arg.clone(),
                    move || {
                        c.request_repaint();
                    },
                ));
            }
        }
        ctx.request_repaint();
    }
}

impl eframe::App for TurboApp {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.frame(ctx);
        if self.live_ui {
            let (inner, outer, maxd) = ctx.input(|i| {
                let vp = i.viewport();
                (vp.inner_rect, vp.outer_rect, vp.maximized.unwrap_or(false))
            });
            if !maxd {
                if let Some(r) = inner {
                    if r.width() >= 960.0 && r.height() >= 640.0 {
                        self.last_ui = Some(UiState {
                            width: r.width(),
                            height: r.height(),
                            x: outer.map(|o| o.left()),
                            y: outer.map(|o| o.top()),
                            show_chart: self.show_chart,
                        });
                    }
                }
            }
        }
    }
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.live_ui {
            let dir = self
                .config_dir_arg
                .clone()
                .unwrap_or_else(tt_engine::default_config_dir);
            if let Some(ref st) = self.last_ui {
                save_ui_state(&dir, st);
            }
        }
    }
}
