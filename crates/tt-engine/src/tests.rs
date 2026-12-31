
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

    let seed_f1 = seed_dir
        .join("turbotorrent_suite")
        .join("alpha")
        .join("data1.bin");
    let seed_f2 = seed_dir
        .join("turbotorrent_suite")
        .join("beta")
        .join("data2.bin");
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

    let got_f1 = std::fs::read(
        leech_dir
            .join("turbotorrent_suite")
            .join("alpha")
            .join("data1.bin"),
    )
    .unwrap();
    let got_f2 = std::fs::read(
        leech_dir
            .join("turbotorrent_suite")
            .join("beta")
            .join("data2.bin"),
    )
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

    let mag_f1 = std::fs::read(
        magnet_dir
            .join("turbotorrent_suite")
            .join("alpha")
            .join("data1.bin"),
    )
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
            (&["skip.bin"], &[0x00u8; 32_768]), // pieces 0, 1 -> priority 0 (skip)
            (&["norm.bin"], &[0x11u8; 32_768]), // pieces 2, 3 -> priority 1 (normal)
            (&["high.bin"], &[0x77u8; 32_768]), // pieces 4, 5 -> priority 7 (high)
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
            let _ = sock
                .write_all(&Handshake::new(ih, rogue_pid).to_bytes())
                .await;
            let mut framed = Framed::new(sock, PeerCodec);
            let _ = framed.send(PeerMessage::HaveAll).await;
            let _ = framed.send(PeerMessage::Unchoke).await;
            while let Some(Ok(msg)) = framed.next().await {
                if let PeerMessage::Request {
                    index,
                    begin,
                    length,
                } = msg
                {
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

    let engine = TorrentEngine::start(Some(base_tmp.join("cfg")))
        .await
        .unwrap();
    let h = engine
        .add_torrent_bytes(&torrent_bytes, dl_dir)
        .await
        .unwrap();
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

    let engine = TorrentEngine::start(Some(base_tmp.join("cfg")))
        .await
        .unwrap();
    let mut cfg = engine.get_config().await;
    cfg.max_active_downloads = 1;
    cfg.enable_public_trackers = false;
    cfg.enable_dht = false;
    engine.update_config(cfg).await.unwrap();

    let t1 =
        TorrentMeta::build_torrent_bytes("q_first", 16_384, &[(&[], &[1u8; 32_768])], &[], &[]);
    let t2 =
        TorrentMeta::build_torrent_bytes("q_second", 16_384, &[(&[], &[2u8; 32_768])], &[], &[]);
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
    let torrent_bytes =
        TorrentMeta::build_torrent_bytes("movable.bin", 16_384, &[(&[], &payload)], &[], &[]);
    std::fs::write(dir_a.join("movable.bin"), &payload).unwrap();

    let engine = TorrentEngine::start(Some(base_tmp.join("cfg")))
        .await
        .unwrap();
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
    assert_eq!(PathBuf::from(&moved_sum.download_dir), dir_b);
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
                    let resp =
                        "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 5\r\n\r\nerror";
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
    let torrent_bytes =
        TorrentMeta::build_torrent_bytes("auto_moved.bin", 16_384, &[(&[], &payload)], &[], &[]);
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
    assert!(
        finished,
        "completed download was not moved from incomplete_dir to final_dir"
    );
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
