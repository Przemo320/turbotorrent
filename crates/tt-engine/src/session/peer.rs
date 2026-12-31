use super::*;
#[allow(clippy::too_many_arguments)]
pub(super) async fn handle_peer_message(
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
            let num_pieces = meta_opt
                .as_ref()
                .map(|m| m.num_pieces())
                .unwrap_or(raw.len() * 8);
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
                let n = meta_opt
                    .as_ref()
                    .map(|m| m.num_pieces())
                    .unwrap_or(p.bitfield.len());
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
            let can_serve = peers.get(&uid).map(|p| !p.am_choking).unwrap_or(false)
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
                        let (valid, disk_error) = match st_clone
                            .verify_and_store_piece(done_piece, piece_bytes)
                            .await
                        {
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
                                        let cache_bytes =
                                            config.write_cache_mb.saturating_mul(1024 * 1024);
                                        if let Err(e) = crate::maintenance::check_disk(
                                            download_dir,
                                            Some(&arc_meta),
                                            config,
                                        ) {
                                            crate::logs::push_log("WARN", "disk", e.to_string());
                                            *state = TorrentState::Error;
                                            return;
                                        }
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
                                                    } else if let Some(ref raw) =
                                                        p.raw_wire_bitfield
                                                    {
                                                        BitField::from_wire(raw, num_p)
                                                    } else {
                                                        BitField::from_wire(
                                                            p.bitfield.as_bytes(),
                                                            num_p,
                                                        )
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
                                                    let info_path = cache_dir.join(format!(
                                                        "{}.info",
                                                        hex::encode(info_hash)
                                                    ));
                                                    let raw_copy = raw_info;
                                                    tokio::spawn(async move {
                                                        let _ =
                                                            tokio::fs::write(info_path, raw_copy)
                                                                .await;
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

pub(super) fn is_network_active(state: TorrentState, killswitch_active: bool) -> bool {
    !killswitch_active
        && matches!(
            state,
            TorrentState::FetchingMetadata | TorrentState::Downloading | TorrentState::Seeding
        )
}

pub(super) fn active_state_for_picker(picker: Option<&PiecePicker>) -> TorrentState {
    match picker {
        Some(pk) if pk.is_complete() => TorrentState::Seeding,
        Some(_) => TorrentState::Downloading,
        None => TorrentState::FetchingMetadata,
    }
}

pub(super) fn disconnect_all_peers(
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
pub(super) fn pick_super_seed_piece(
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

pub(super) fn maybe_express_interest_and_fill(peer: &mut PeerState, picker: &mut PiecePicker) {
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

pub(super) fn fill_peer_pipeline(peer: &mut PeerState, picker: &mut PiecePicker) {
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

pub(super) fn refill_all_peers(
    peers: &mut HashMap<u64, PeerState>,
    picker_opt: Option<&mut PiecePicker>,
) {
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
pub(super) fn dial_candidates(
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
pub(super) fn spawn_webseed_jobs(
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
        spawn_network(async move {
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

pub(super) async fn connect_configured_tcp(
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

pub(super) async fn try_bt_handshake<S>(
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
pub(super) fn spawn_outbound_peer_task(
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
    spawn_network(async move {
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
                                    ready = Some((Box::new(s), hs, format!("{source} (uTP MSE)")));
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
pub(super) fn spawn_inbound_peer_task(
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
    spawn_network(async move {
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
pub(super) async fn run_framed_peer_loop<S>(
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
