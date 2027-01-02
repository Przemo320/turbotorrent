use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use tokio::sync::mpsc as tmpsc;
use tt_engine::{
    list_network_interfaces, AddRssFeedRequest, AddRssRuleRequest, AddTorrentRequest,
    BulkTorrentRequest, CategoryConfig, CreateTorrentRequest, DetectedIndexer, EngineConfig,
    ImportProvidersRequest, NetworkInterfaceInfo, PortCheckRequest, PortCheckResponse, RssState,
    SearchProvider, SearchQueryRequest, SearchResponse, TestProviderResponse, TorrentDetails,
    TorrentEngine, TorrentPreview, UpdateCheckRequest, UpdateCheckResponse, UpdateTorrentOptions,
    WsSnapshot,
};

pub enum Cmd {
    Play(String),
    AddTorrent(AddTorrentRequest),
    PreviewTorrent(u64, AddTorrentRequest),
    CreateTorrent(CreateTorrentRequest),
    Pause(String),
    Resume(String),
    PauseAll,
    ResumeAll,
    Recheck(String),
    MoveStorage(String, String),
    Remove(String, bool),
    QueueAction(String, String),
    Reannounce(String),
    AddTracker(String, String),
    UpdateOptions(String, UpdateTorrentOptions),
    BulkAction(BulkTorrentRequest),
    SetSelectedDetails(Option<String>),
    UpdateConfig(EngineConfig),
    UpdateCategories(Vec<CategoryConfig>),
    RefreshRss,
    AddRssFeed(AddRssFeedRequest),
    RemoveRssFeed(String),
    AddRssRule(AddRssRuleRequest),
    RemoveRssRule(String),
    DownloadRssItem(String, Option<String>),
    Search(SearchQueryRequest),
    UpdateProviders(Vec<SearchProvider>),
    TestProvider(SearchProvider),
    DetectLocalIndexers,
    ImportProviders(String),
    ExportProviders(String),
    PortCheck,
    ListInterfaces,
    CheckUpdate(String, bool),
    InstallUpdate(UpdateCheckResponse),
    Shutdown,
}

#[derive(Clone, Debug)]
pub enum UpdateInstallStage {
    Downloading { done: u64, total: u64 },
    Verifying,
    Extracting,
    Installing,
    ReadyToRestart(PathBuf),
    Failed(String),
}

impl UpdateInstallStage {
    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Downloading { .. } | Self::Verifying | Self::Extracting | Self::Installing
        )
    }
}

pub struct ReadyPayload {
    pub listen_port: u16,
    pub config: EngineConfig,
    pub categories: Vec<CategoryConfig>,
    pub rss: RssState,
    pub providers: Vec<SearchProvider>,
    pub interfaces: Vec<NetworkInterfaceInfo>,
}

pub enum Evt {
    Ready(Box<ReadyPayload>),
    StartupError(String),
    Snapshot(Box<WsSnapshot>),
    Details(Box<TorrentDetails>),
    Preview(u64, Box<TorrentPreview>),
    PreviewError(u64, String),
    Created,
    Config(Box<EngineConfig>),
    Categories(Vec<CategoryConfig>),
    Rss(Box<RssState>),
    Providers(Vec<SearchProvider>),
    SearchDone(Box<SearchResponse>),
    ProviderTested(String, TestProviderResponse),
    DetectedIndexers(Vec<DetectedIndexer>),
    PortChecked(PortCheckResponse),
    Interfaces(Vec<NetworkInterfaceInfo>),
    UpdateChecked(UpdateCheckResponse, bool),
    UpdateInstallProgress(UpdateInstallStage),
    Toast(String, bool),
    ShutdownDone,
}

pub struct EngineBridge {
    cmd_tx: tmpsc::UnboundedSender<Cmd>,
    evt_rx: Receiver<Evt>,
}

impl EngineBridge {
    pub fn spawn(config_dir: Option<PathBuf>, repaint: impl Fn() + Send + Sync + 'static) -> Self {
        let (cmd_tx, mut cmd_rx) = tmpsc::unbounded_channel::<Cmd>();
        let (evt_tx, evt_rx): (Sender<Evt>, Receiver<Evt>) = mpsc::channel();
        let repaint = std::sync::Arc::new(repaint);

        std::thread::Builder::new()
            .name("tt-engine-rt".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        let _ = evt_tx.send(Evt::StartupError(format!(
                            "Nie udało się uruchomić runtime Tokio: {e}"
                        )));
                        repaint();
                        return;
                    }
                };

                rt.block_on(async move {
                    let send = |evt: Evt| {
                        let _ = evt_tx.send(evt);
                        repaint();
                    };

                    let engine = match TorrentEngine::start(config_dir).await {
                        Ok(eng) => eng,
                        Err(e) => {
                            send(Evt::StartupError(format!(
                                "Nie udało się uruchomić silnika TurboTorrent: {e}"
                            )));
                            return;
                        }
                    };

                    if let Ok(token)=std::env::var("TT_AUTH_TOKEN"){
 if token.trim().len()>=24{
 if let Err(e)=tt_daemon::start_panel(engine.clone(),17891,token.trim().to_owned()).await{send(Evt::Toast(format!("WebUI: {e}"),true));}
 }else{send(Evt::Toast("WebUI: minimum 24 znaki tokenu".into(),true));}
 }
 let ready = ReadyPayload {
                        listen_port: engine.listen_port(),
                        config: engine.get_config().await,
                        categories: engine.get_categories().await,
                        rss: engine.rss_state().await,
                        providers: engine.get_search_providers().await,
                        interfaces: list_network_interfaces(),
                    };
                    send(Evt::Ready(Box::new(ready)));

                    let mut ws_rx = engine.subscribe_ws();
                    let mut selected_id: Option<String> = None;
                    let mut tick = tokio::time::interval(Duration::from_millis(750));
                    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

                    loop {
                        tokio::select! {
                            snap_res = ws_rx.recv() => {
                                match snap_res {
                                    Ok(snap) => {
                                        send(Evt::Snapshot(Box::new(snap)));
                                    }
                                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                                        let snap = engine.build_ws_snapshot().await;
                                        send(Evt::Snapshot(Box::new(snap)));
                                    }
                                    Err(tokio::sync::broadcast::error::RecvError::Closed) => {}
                                }
                            }
                            _ = tick.tick() => {
                                if let Some(ref id) = selected_id {
                                    if let Ok(det) = engine.get_details(id).await {
                                        send(Evt::Details(Box::new(det)));
                                    }
                                }
                            }
                            maybe_cmd = cmd_rx.recv() => {
                                let Some(cmd) = maybe_cmd else {
                                    engine.shutdown().await;
                                    break;
                                };
                                if matches!(cmd, Cmd::Shutdown) {
                                    let _ = tokio::time::timeout(
                                        Duration::from_secs(3),
                                        engine.shutdown(),
                                    ).await;
                                    send(Evt::ShutdownDone);
                                    break;
                                }
                                match cmd {
 Cmd::Play(id)=>match tt_daemon::play(engine.clone(),id).await{Ok(m)=>send(Evt::Toast(m,false)),Err(e)=>send(Evt::Toast(e,true))},
                                    Cmd::SetSelectedDetails(id) => {
                                        selected_id = id.clone();
                                        if let Some(id) = id {
                                            if let Ok(det) = engine.get_details(&id).await {
                                                send(Evt::Details(Box::new(det)));
                                            }
                                        }
                                    }
                                    Cmd::AddTorrent(req) => match engine.add_torrent(req).await {
                                        Ok(s) => {
                                            send(Evt::Toast(format!("Dodano: {}", s.name), false));
                                            send(Evt::Snapshot(Box::new(engine.build_ws_snapshot().await)));
                                        }
                                        Err(e) => send(Evt::Toast(format!("Błąd dodawania: {e}"), true)),
                                    },
                                    Cmd::PreviewTorrent(id, req) => match engine.preview_torrent(req).await {
                                        Ok(pv) => send(Evt::Preview(id, Box::new(pv))),
                                        Err(e) => send(Evt::PreviewError(id, format!("{e}"))),
                                    },
                                    Cmd::CreateTorrent(req) => match engine.create_torrent(req).await {
                                        Ok(res) => {
                                            send(Evt::Toast(format!("Utworzono: {}", res.name), false));
                                            send(Evt::Created);
                                            send(Evt::Snapshot(Box::new(engine.build_ws_snapshot().await)));
                                        }
                                        Err(e) => send(Evt::Toast(format!("Błąd tworzenia .torrent: {e}"), true)),
                                    },
                                    Cmd::Pause(id) => {
                                        if let Err(e) = engine.pause_torrent(&id).await {
                                            send(Evt::Toast(format!("{e}"), true));
                                        }
                                        send(Evt::Snapshot(Box::new(engine.build_ws_snapshot().await)));
                                    }
                                    Cmd::Resume(id) => {
                                        if let Err(e) = engine.resume_torrent(&id).await {
                                            send(Evt::Toast(format!("{e}"), true));
                                        }
                                        send(Evt::Snapshot(Box::new(engine.build_ws_snapshot().await)));
                                    }
                                    Cmd::PauseAll => {
                                        engine.pause_all().await;
                                        send(Evt::Snapshot(Box::new(engine.build_ws_snapshot().await)));
                                    }
                                    Cmd::ResumeAll => {
                                        engine.resume_all().await;
                                        send(Evt::Snapshot(Box::new(engine.build_ws_snapshot().await)));
                                    }
                                    Cmd::Recheck(id) => {
                                        match engine.force_recheck(&id).await {
                                            Ok(_) => send(Evt::Toast("Rozpoczęto sprawdzanie plików".into(), false)),
                                            Err(e) => send(Evt::Toast(format!("{e}"), true)),
                                        }
                                        send(Evt::Snapshot(Box::new(engine.build_ws_snapshot().await)));
                                    }
                                    Cmd::MoveStorage(id, dir) => {
                                        match engine.move_torrent_storage(&id, dir).await {
                                            Ok(_) => send(Evt::Toast("Przeniesiono dane torrenta".into(), false)),
                                            Err(e) => send(Evt::Toast(format!("Błąd przenoszenia: {e}"), true)),
                                        }
                                        send(Evt::Snapshot(Box::new(engine.build_ws_snapshot().await)));
                                    }
                                    Cmd::Remove(id, delete_files) => {
                                        match engine.remove_torrent(&id, delete_files).await {
                                            Ok(_) => send(Evt::Toast("Usunięto torrent".into(), false)),
                                            Err(e) => send(Evt::Toast(format!("{e}"), true)),
                                        }
                                        if selected_id.as_deref() == Some(id.as_str()) {
                                            selected_id = None;
                                        }
                                        send(Evt::Snapshot(Box::new(engine.build_ws_snapshot().await)));
                                    }
                                    Cmd::QueueAction(id, act) => {
                                        if let Err(e) = engine.move_in_queue(&id, &act).await {
                                            send(Evt::Toast(format!("{e}"), true));
                                        }
                                        send(Evt::Snapshot(Box::new(engine.build_ws_snapshot().await)));
                                    }
                                    Cmd::Reannounce(id) => {
                                        match engine.reannounce_torrent(&id).await {
                                            Ok(_) => send(Evt::Toast("Ponowiono zgłoszenie do trackerów".into(), false)),
                                            Err(e) => send(Evt::Toast(format!("{e}"), true)),
                                        }
                                    }
                                    Cmd::AddTracker(id, url) => {
                                        match engine.add_tracker(&id, url).await {
                                            Ok(_) => send(Evt::Toast("Dodano tracker".into(), false)),
                                            Err(e) => send(Evt::Toast(format!("{e}"), true)),
                                        }
                                        if let Ok(det) = engine.get_details(&id).await {
                                            send(Evt::Details(Box::new(det)));
                                        }
                                    }
                                    Cmd::UpdateOptions(id, opts) => {
                                        match engine.update_torrent_options(&id, opts).await {
                                            Ok(_) => send(Evt::Toast("Zapisano ustawienia torrenta".into(), false)),
                                            Err(e) => send(Evt::Toast(format!("{e}"), true)),
                                        }
                                        if let Ok(det) = engine.get_details(&id).await {
                                            send(Evt::Details(Box::new(det)));
                                        }
                                        send(Evt::Snapshot(Box::new(engine.build_ws_snapshot().await)));
                                    }
                                    Cmd::BulkAction(req) => {
                                        match engine.bulk_action(req).await {
                                            Ok(n) => send(Evt::Toast(format!("Przetworzono elementów: {n}"), false)),
                                            Err(e) => send(Evt::Toast(format!("{e}"), true)),
                                        }
                                        send(Evt::Snapshot(Box::new(engine.build_ws_snapshot().await)));
                                    }
                                    Cmd::UpdateConfig(cfg) => {
                                        match engine.update_config(cfg).await {
                                            Ok(updated) => {
                                                send(Evt::Config(Box::new(updated)));
                                                send(Evt::Toast("Zapisano ustawienia".into(), false));
                                            }
                                            Err(e) => send(Evt::Toast(format!("Błąd zapisu: {e}"), true)),
                                        }
                                    }
                                    Cmd::UpdateCategories(cats) => {
                                        match engine.update_categories(cats).await {
                                            Ok(updated) => {
                                                send(Evt::Categories(updated));
                                                send(Evt::Toast("Zapisano kategorie".into(), false));
                                            }
                                            Err(e) => send(Evt::Toast(format!("{e}"), true)),
                                        }
                                    }
                                    Cmd::RefreshRss => {
                                        let eng = engine.clone();
                                        let tx = evt_tx.clone();
                                        let rp = std::sync::Arc::clone(&repaint);
                                        tokio::spawn(async move {
                                            let st = eng.refresh_rss().await;
                                            let _ = tx.send(Evt::Rss(Box::new(st)));
                                            let _ = tx.send(Evt::Toast("Odświeżono kanały RSS".into(), false));
                                            rp();
                                        });
                                    }
                                    Cmd::AddRssFeed(req) => {
                                        match engine.add_rss_feed(req).await {
                                            Ok(_) => send(Evt::Toast("Dodano kanał RSS".into(), false)),
                                            Err(e) => send(Evt::Toast(format!("{e}"), true)),
                                        }
                                        send(Evt::Rss(Box::new(engine.rss_state().await)));
                                    }
                                    Cmd::RemoveRssFeed(id) => {
                                        engine.remove_rss_feed(&id).await;
                                        send(Evt::Rss(Box::new(engine.rss_state().await)));
                                    }
                                    Cmd::AddRssRule(req) => {
                                        match engine.add_rss_rule(req).await {
                                            Ok(_) => send(Evt::Toast("Dodano regułę RSS".into(), false)),
                                            Err(e) => send(Evt::Toast(format!("{e}"), true)),
                                        }
                                        send(Evt::Rss(Box::new(engine.rss_state().await)));
                                    }
                                    Cmd::RemoveRssRule(id) => {
                                        engine.remove_rss_rule(&id).await;
                                        send(Evt::Rss(Box::new(engine.rss_state().await)));
                                    }
                                    Cmd::DownloadRssItem(link, cat) => {
                                        match engine.download_rss_item(link, cat).await {
                                            Ok(s) => {
                                                send(Evt::Toast(format!("Dodano z RSS: {}", s.name), false));
                                                send(Evt::Snapshot(Box::new(engine.build_ws_snapshot().await)));
                                            }
                                            Err(e) => send(Evt::Toast(format!("{e}"), true)),
                                        }
                                    }
                                    Cmd::Search(req) => {
                                        let eng = engine.clone();
                                        let tx = evt_tx.clone();
                                        let rp = std::sync::Arc::clone(&repaint);
                                        tokio::spawn(async move {
                                            let res = eng.search_torrents(req).await;
                                            let _ = tx.send(Evt::SearchDone(Box::new(res)));
                                            rp();
                                        });
                                    }
                                    Cmd::UpdateProviders(list) => {
                                        let updated = engine.update_search_providers(list).await;
                                        send(Evt::Providers(updated));
                                        send(Evt::Toast("Zapisano źródła wyszukiwania".into(), false));
                                    }
                                    Cmd::TestProvider(p) => {
                                        let eng = engine.clone();
                                        let tx = evt_tx.clone();
                                        let rp = std::sync::Arc::clone(&repaint);
                                        let id = p.id.clone();
                                        tokio::spawn(async move {
                                            let res = eng.test_search_provider(p).await;
                                            let _ = tx.send(Evt::ProviderTested(id, res));
                                            rp();
                                        });
                                    }
                                    Cmd::DetectLocalIndexers => {
                                        let eng = engine.clone();
                                        let tx = evt_tx.clone();
                                        let rp = std::sync::Arc::clone(&repaint);
                                        tokio::spawn(async move {
                                            let found = eng.detect_local_indexers().await;
                                            let _ = tx.send(Evt::DetectedIndexers(found));
                                            rp();
                                        });
                                    }
                                    Cmd::ImportProviders(path) => {
                                        match engine
                                            .import_search_providers(ImportProvidersRequest {
                                                path,
                                                json_text: String::new(),
                                            })
                                            .await
                                        {
                                            Ok(res) => {
                                                send(Evt::Providers(res.providers));
                                                send(Evt::Toast(
                                                    format!("Zaimportowano źródeł: {}", res.imported),
                                                    false,
                                                ));
                                            }
                                            Err(e) => send(Evt::Toast(format!("{e}"), true)),
                                        }
                                    }
                                    Cmd::ExportProviders(path) => {
                                        match engine.export_search_providers(&path).await {
                                            Ok(n) => send(Evt::Toast(
                                                format!("Wyeksportowano źródeł: {n}"),
                                                false,
                                            )),
                                            Err(e) => send(Evt::Toast(format!("{e}"), true)),
                                        }
                                    }
                                    Cmd::PortCheck => {
                                        let eng = engine.clone();
                                        let tx = evt_tx.clone();
                                        let rp = std::sync::Arc::clone(&repaint);
                                        tokio::spawn(async move {
                                            let res = eng.port_check(PortCheckRequest::default()).await;
                                            let _ = tx.send(Evt::PortChecked(res));
                                            rp();
                                        });
                                    }
                                    Cmd::ListInterfaces => {
                                        send(Evt::Interfaces(list_network_interfaces()));
                                    }
                                    Cmd::CheckUpdate(url, silent) => {
                                        let eng = engine.clone();
                                        let tx = evt_tx.clone();
                                        let rp = std::sync::Arc::clone(&repaint);
                                        tokio::spawn(async move {
                                            let req = UpdateCheckRequest {
                                                url: if url.trim().is_empty() { None } else { Some(url) },
                                                current_version: Some(crate::theme::APP_VERSION.to_string()),
                                            };
                                            match eng.check_update(req).await {
                                                Ok(u) => { let _ = tx.send(Evt::UpdateChecked(u, silent)); }
                                                Err(e) => {
                                                    if !silent {
                                                        let _ = tx.send(Evt::Toast(format!("Aktualizacje: {e}"), true));
                                                    }
                                                }
                                            }
                                            rp();
                                        });
                                    }
                                    Cmd::InstallUpdate(info) => {
                                        let eng = engine.clone();
                                        let tx = evt_tx.clone();
                                        let rp = std::sync::Arc::clone(&repaint);
                                        tokio::spawn(async move {
                                            let emit = |s: UpdateInstallStage| {
                                                let _ = tx.send(Evt::UpdateInstallProgress(s));
                                                rp();
                                            };
                                            emit(UpdateInstallStage::Downloading {
                                                done: 0,
                                                total: info.asset_size,
                                            });
                                            let tx_dl = tx.clone();
                                            let rp_dl = std::sync::Arc::clone(&rp);
                                            let portable = match eng
                                                .download_update_asset(&info, move |done, total| {
                                                    let _ = tx_dl.send(Evt::UpdateInstallProgress(
                                                        UpdateInstallStage::Downloading { done, total },
                                                    ));
                                                    rp_dl();
                                                })
                                                .await
                                            {
                                                Ok(p) => p,
                                                Err(e) => {
                                                    emit(UpdateInstallStage::Failed(e.to_string()));
                                                    return;
                                                }
                                            };
                                            let tmp_root = portable.parent().map(|p| p.to_path_buf());
                                            emit(UpdateInstallStage::Verifying);
                                            if let Err(e) = eng.verify_update_sha256(&info, &portable).await {
                                                if let Some(d) = tmp_root {
                                                    let _ = tokio::fs::remove_dir_all(d).await;
                                                }
                                                emit(UpdateInstallStage::Failed(e.to_string()));
                                                return;
                                            }
                                            emit(UpdateInstallStage::Extracting);
                                            let extract_dir = tmp_root
                                                .as_deref()
                                                .unwrap_or_else(|| std::path::Path::new("."))
                                                .join("extracted");
                                            let portable_clone = portable.clone();
                                            let staged = match tokio::task::spawn_blocking(move || {
                                                crate::win_chrome::extract_portable_update(
                                                    &portable_clone,
                                                    &extract_dir,
                                                )
                                            })
                                            .await
                                            {
                                                Ok(Ok(p)) => p,
                                                Ok(Err(e)) => {
                                                    if let Some(d) = tmp_root {
                                                        let _ = tokio::fs::remove_dir_all(d).await;
                                                    }
                                                    emit(UpdateInstallStage::Failed(e));
                                                    return;
                                                }
                                                Err(e) => {
                                                    if let Some(d) = tmp_root {
                                                        let _ = tokio::fs::remove_dir_all(d).await;
                                                    }
                                                    emit(UpdateInstallStage::Failed(e.to_string()));
                                                    return;
                                                }
                                            };
                                            emit(UpdateInstallStage::Installing);
                                            let ver = info.latest_version.clone();
                                            let res = tokio::task::spawn_blocking(move || {
                                                let current = std::env::current_exe().map_err(|e| {
                                                    format!("Nie można ustalić ścieżki programu: {e}")
                                                })?;
                                                crate::win_chrome::atomic_replace_bundle(&current, &staged)?;
                                                crate::win_chrome::update_uninstall_display_version(&ver);
                                                Ok::<PathBuf, String>(current)
                                            })
                                            .await;
                                            if let Some(d) = tmp_root {
                                                let _ = tokio::fs::remove_dir_all(d).await;
                                            }
                                            match res {
                                                Ok(Ok(exe)) => {
                                                    emit(UpdateInstallStage::ReadyToRestart(exe));
                                                }
                                                Ok(Err(e)) => {
                                                    emit(UpdateInstallStage::Failed(e));
                                                }
                                                Err(e) => {
                                                    emit(UpdateInstallStage::Failed(e.to_string()));
                                                }
                                            }
                                        });
                                    }
                                    Cmd::Shutdown => unreachable!(),
                                }
                            }
                        }
                    }
                });
            })
            .expect("Nie udało się utworzyć wątku silnika");

        Self { cmd_tx, evt_rx }
    }

    pub fn send(&self, cmd: Cmd) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn try_recv(&self) -> Option<Evt> {
        self.evt_rx.try_recv().ok()
    }
}
