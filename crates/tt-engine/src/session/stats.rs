use super::*;
pub(super) fn compute_file_details(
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

pub(super) fn build_canonical_magnet_uri(
    info_hash: [u8; 20],
    name: &str,
    trackers: &[TrackerDetail],
) -> String {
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

pub(super) fn build_canonical_magnet_uri_urls(
    info_hash_hex: &str,
    name: &str,
    trackers: &[String],
) -> String {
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

pub(super) fn peer_id_to_client(peer_id: &[u8; 20]) -> String {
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
pub(super) fn build_initial_details(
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
pub(super) fn build_live_details(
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

pub(super) fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(super) fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
