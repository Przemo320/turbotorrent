use super::*;
#[allow(clippy::too_many_arguments)]
pub(super) fn trigger_discovery(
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
        spawn_network(async move {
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
            spawn_network(async move {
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
