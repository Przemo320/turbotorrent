pub mod dht;
pub mod lpd;
pub mod nat;
pub mod tracker;
pub mod utp_mux;
pub mod webseed;

pub use dht::*;
pub use lpd::*;
pub use nat::*;
pub use tracker::*;
pub use utp_mux::*;
pub use webseed::*;

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::UdpSocket;
    use tokio::sync::mpsc;
    use tt_bencode::BOwned;
    use tt_proto::encode_compact_ipv4;

    #[test]
    fn test_parse_http_tracker_compact_response() {
        let peer: SocketAddr = "127.0.0.1:51413".parse().unwrap();
        let mut d = BOwned::dict();
        d.insert("interval", BOwned::Int(600));
        d.insert("complete", BOwned::Int(12));
        d.insert("incomplete", BOwned::Int(3));
        d.insert("peers", BOwned::Bytes(encode_compact_ipv4(&[peer])));

        let res = parse_http_tracker_body(&d.encode()).unwrap();
        assert_eq!(res.interval_secs, 600);
        assert_eq!(res.seeders, 12);
        assert_eq!(res.leechers, 3);
        assert_eq!(res.peers, vec![peer]);
    }

    #[tokio::test]
    async fn test_udp_tracker_bep15_loopback() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let srv_addr = server.local_addr().unwrap();

        let srv_task = tokio::spawn(async move {
            let mut buf = [0u8; 512];
            let (n, peer_addr) = server.recv_from(&mut buf).await.unwrap();
            assert_eq!(n, 16);
            let tx_id = &buf[12..16];
            let mut conn_resp = [0u8; 16];
            conn_resp[0..4].copy_from_slice(&0u32.to_be_bytes());
            conn_resp[4..8].copy_from_slice(tx_id);
            conn_resp[8..16].copy_from_slice(&0xDEAD_BEEF_CAFE_BABEu64.to_be_bytes());
            server.send_to(&conn_resp, peer_addr).await.unwrap();

            let (n2, peer_addr2) = server.recv_from(&mut buf).await.unwrap();
            assert_eq!(n2, 98);
            let tx2 = &buf[12..16];
            let mut ann_resp = Vec::with_capacity(26);
            ann_resp.extend_from_slice(&1u32.to_be_bytes());
            ann_resp.extend_from_slice(tx2);
            ann_resp.extend_from_slice(&120u32.to_be_bytes());
            ann_resp.extend_from_slice(&2u32.to_be_bytes());
            ann_resp.extend_from_slice(&5u32.to_be_bytes());
            ann_resp.extend_from_slice(&[127, 0, 0, 1]);
            ann_resp.extend_from_slice(&6881u16.to_be_bytes());
            server.send_to(&ann_resp, peer_addr2).await.unwrap();
        });

        let client = TrackerClient::new();
        let params = AnnounceParams {
            info_hash: [0x33; 20],
            peer_id: [0x44; 20],
            port: 6889,
            uploaded: 0,
            downloaded: 0,
            left: 16384,
            num_want: 50,
            event: AnnounceEvent::Started,
        };
        let url = format!("udp://{srv_addr}/announce");
        let resp = client.announce(&url, &params).await.unwrap();
        assert_eq!(resp.seeders, 5);
        assert_eq!(
            resp.peers,
            vec![SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 6881))]
        );
        srv_task.await.unwrap();
    }

    #[tokio::test]
    async fn test_dht_local_get_peers_exchange() {
        let responder = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let resp_addr = responder.local_addr().unwrap();
        let expected_peer: SocketAddr = "127.0.0.1:55111".parse().unwrap();

        let responder_task = tokio::spawn(async move {
            let mut buf = [0u8; 1024];
            if let Ok((n, client_addr)) = responder.recv_from(&mut buf).await {
                let msg = tt_bencode::parse(&buf[..n]).unwrap();
                let tid = msg.dict_get(b"t").unwrap().as_bytes().unwrap();
                let mut r = BOwned::dict();
                r.insert("id", BOwned::Bytes(vec![0x99; 20]));
                r.insert("token", BOwned::str("tok"));
                r.insert(
                    "values",
                    BOwned::List(vec![BOwned::Bytes(encode_compact_ipv4(&[expected_peer]))]),
                );
                let pkt = wrap_krpc_response(tid, r);
                responder.send_to(&pkt, client_addr).await.unwrap();
            }
        });

        let dht = DhtNode::bind(0).await.unwrap();
        dht.add_known_addr(resp_addr).await;
        let peers = dht.lookup_peers([0xAA; 20]).await;
        assert!(peers.contains(&expected_peer));
        responder_task.await.unwrap();
    }

    #[tokio::test]
    async fn test_nat_pmp_rpc_loopback() {
        let gw = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let gw_addr = gw.local_addr().unwrap();
        let gw_task = tokio::spawn(async move {
            let mut buf = [0u8; 32];
            for _ in 0..2 {
                let (n, from) = gw.recv_from(&mut buf).await.unwrap();
                assert_eq!(n, 12);
                let mut resp = [0u8; 16];
                resp[0] = 0;
                resp[1] = 128 + buf[1];
                resp[8..10].copy_from_slice(&buf[4..6]);
                resp[10..12].copy_from_slice(&buf[6..8]);
                gw.send_to(&resp, from).await.unwrap();
            }
        });

        let mapped = nat_pmp_map_addr(gw_addr, 51413).await.unwrap();
        assert_eq!(mapped, 51413);
        gw_task.await.unwrap();
    }

    #[test]
    fn test_lpd_bep14_packet_roundtrip() {
        let ih = [0xABu8; 20];
        let pkt = format_lpd_packet(&ih, 51413);
        let parsed = parse_lpd_packet(&pkt).unwrap();
        assert_eq!(parsed.info_hash, ih);
        assert_eq!(parsed.port, 51413);
    }

    #[tokio::test]
    async fn test_utp_multiplexer_loopback_stream() {
        let (tx_srv, mut rx_srv) = mpsc::channel(8);
        let (tx_cli, _rx_cli) = mpsc::channel(8);

        let mux_srv = UtpMultiplexer::bind(0, tx_srv).await.unwrap();
        let mux_cli = UtpMultiplexer::bind(0, tx_cli).await.unwrap();

        let srv_addr = SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::LOCALHOST,
            mux_srv.local_port(),
        ));
        let mut cli_stream = mux_cli.connect(srv_addr).await.unwrap();
        let (mut srv_stream, _) = rx_srv.recv().await.unwrap();

        cli_stream.write_all(b"utp-turbo-hello").await.unwrap();
        cli_stream.flush().await.unwrap();
        let mut buf = [0u8; 15];
        srv_stream.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"utp-turbo-hello");
    }

    #[tokio::test]
    async fn test_dht_k_buckets_ipv6_and_persistence() {
        let self_id = [0x00u8; 20];
        let mut rt = RoutingTable::new(self_id);
        // Ignore own node_id
        rt.insert(DhtContact {
            id: self_id,
            addr: "127.0.0.1:6881".parse().unwrap(),
        });
        assert_eq!(rt.len(), 0);

        // Same bucket (MSB = 0x80 -> bucket 0): cap is KADEMLIA_K = 8
        for i in 1..=12u8 {
            let mut id = [0u8; 20];
            id[0] = 0x80;
            id[19] = i;
            rt.insert(DhtContact {
                id,
                addr: SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(10, 0, 0, i), 6881)),
            });
        }
        assert_eq!(rt.all_contacts(false).len(), KADEMLIA_K);

        // IPv6 contact in BEP 32 compact roundtrip
        let v6_contact = DhtContact {
            id: [0x55u8; 20],
            addr: "[2001:db8::1]:6881".parse().unwrap(),
        };
        let enc6 = encode_compact_nodes6(&[v6_contact]);
        assert_eq!(enc6.len(), 38);
        assert_eq!(parse_compact_nodes6(&enc6), vec![v6_contact]);

        // Save/load dht.dat
        let tmp = std::env::temp_dir().join(format!(
            "tt_dht_dat_{}.dat",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let node1 = DhtNode::bind(0).await.unwrap();
        node1
            .insert_contact(DhtContact {
                id: [0x77u8; 20],
                addr: "127.0.0.1:19999".parse().unwrap(),
            })
            .await;
        node1.save_state(&tmp).await.unwrap();

        let node2 = DhtNode::bind_with_state(0, Some(&tmp)).await.unwrap();
        assert_eq!(node2.node_id(), node1.node_id());
        let loaded = node2.closest_contacts(&[0x77u8; 20], 4, false).await;
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].addr, "127.0.0.1:19999".parse().unwrap());
        let _ = std::fs::remove_file(&tmp);
    }

    #[tokio::test]
    async fn test_dht_token_rotation_and_announce_peer_exchange() {
        let mut tm = TokenManager::new();
        let ip: std::net::IpAddr = "127.0.0.1".parse().unwrap();
        let tok1 = tm.token_for(ip);
        assert_eq!(tok1.len(), 8);
        assert!(tm.validate(ip, &tok1));

        // 1 rotation keeps previous token valid
        tm.force_rotate();
        let tok2 = tm.token_for(ip);
        assert_ne!(tok1, tok2);
        assert!(tm.validate(ip, &tok1));
        assert!(tm.validate(ip, &tok2));

        // 2 rotations expire oldest token
        tm.force_rotate();
        assert!(!tm.validate(ip, &tok1));
        assert!(tm.validate(ip, &tok2));

        // Live UDP exchange: node_b gets token via get_peers + announces to node_a; node_c discovers it
        let node_a = DhtNode::bind(0).await.unwrap();
        let a_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, node_a.local_port()));
        let ih = [0xCDu8; 20];

        let node_b = DhtNode::bind(0).await.unwrap();
        node_b.add_known_addr(a_addr).await;
        let _ = node_b.lookup_and_announce(ih, Some(51234)).await;
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;

        let node_c = DhtNode::bind(0).await.unwrap();
        node_c.add_known_addr(a_addr).await;
        let found = node_c.lookup_peers(ih).await;
        assert!(found.contains(&SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::LOCALHOST,
            51234
        ))));
    }

    #[tokio::test]
    async fn test_utp_loopback_retransmission_with_simulated_packet_loss() {
        let (tx_srv, mut rx_srv) = mpsc::channel(8);
        let (tx_cli, _rx_cli) = mpsc::channel(8);

        let mux_srv = UtpMultiplexer::bind(0, tx_srv).await.unwrap();
        let mux_cli = UtpMultiplexer::bind(0, tx_cli).await.unwrap();
        // Drop every 3rd incoming DATA packet on the receiver to trigger SACK + RTO retransmits
        mux_srv.set_simulated_loss_every_n(3);

        let srv_addr = SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::LOCALHOST,
            mux_srv.local_port(),
        ));
        let mut cli_stream = mux_cli.connect(srv_addr).await.unwrap();
        let (mut srv_stream, _) = rx_srv.recv().await.unwrap();

        let payload: Vec<u8> = (0..24_576u32).map(|i| (i % 249) as u8).collect();
        let expected = payload.clone();
        let writer = tokio::spawn(async move {
            cli_stream.write_all(&payload).await.unwrap();
            cli_stream.flush().await.unwrap();
            let _ = cli_stream.shutdown().await;
        });

        let mut received = Vec::with_capacity(expected.len());
        tokio::time::timeout(
            std::time::Duration::from_secs(6),
            srv_stream.read_to_end(&mut received),
        )
        .await
        .expect("uTP lossy transfer timed out")
        .unwrap();
        writer.await.unwrap();
        assert_eq!(received, expected);
    }

    #[tokio::test]
    async fn test_tracker_scrape_http_and_udp() {
        assert_eq!(
            announce_to_scrape_url("https://tr.example.com/announce?pass=abc").as_deref(),
            Some("https://tr.example.com/scrape?pass=abc")
        );
        assert_eq!(announce_to_scrape_url("https://tr.example.com/events"), None);

        let ih = [0x7Au8; 20];
        let mut file_entry = BOwned::dict();
        file_entry.insert("complete", BOwned::Int(42));
        file_entry.insert("downloaded", BOwned::Int(310));
        file_entry.insert("incomplete", BOwned::Int(9));
        let mut files = BOwned::dict();
        files.insert(ih.to_vec(), file_entry);
        let mut root = BOwned::dict();
        root.insert("files", files);

        let parsed = parse_http_scrape_body(&root.encode(), &ih).unwrap();
        assert_eq!(
            parsed,
            ScrapeResponse {
                seeders: 42,
                completed: 310,
                leechers: 9
            }
        );

        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let srv_addr = server.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let mut buf = [0u8; 256];
            let (n, peer) = server.recv_from(&mut buf).await.unwrap();
            assert_eq!(n, 16);
            let mut conn = [0u8; 16];
            conn[0..4].copy_from_slice(&0u32.to_be_bytes());
            conn[4..8].copy_from_slice(&buf[12..16]);
            conn[8..16].copy_from_slice(&0x1234_5678_9ABC_DEF0u64.to_be_bytes());
            server.send_to(&conn, peer).await.unwrap();

            let (n2, peer2) = server.recv_from(&mut buf).await.unwrap();
            assert_eq!(n2, 36);
            assert_eq!(u32::from_be_bytes(buf[8..12].try_into().unwrap()), 2);
            let mut resp = [0u8; 20];
            resp[0..4].copy_from_slice(&2u32.to_be_bytes());
            resp[4..8].copy_from_slice(&buf[12..16]);
            resp[8..12].copy_from_slice(&15u32.to_be_bytes());
            resp[12..16].copy_from_slice(&99u32.to_be_bytes());
            resp[16..20].copy_from_slice(&4u32.to_be_bytes());
            server.send_to(&resp, peer2).await.unwrap();
        });

        let client = TrackerClient::new();
        let udp_res = client
            .scrape(&format!("udp://{srv_addr}/announce"), ih)
            .await
            .unwrap();
        assert_eq!(
            udp_res,
            ScrapeResponse {
                seeders: 15,
                completed: 99,
                leechers: 4
            }
        );
        srv.await.unwrap();
    }

    #[tokio::test]
    async fn test_strict_bind_ip_dht_utp_and_tracker() {
        let local_ip = std::net::IpAddr::V4(Ipv4Addr::LOCALHOST);
        let dht = DhtNode::bind_with_state_and_ip(0, None, Some(local_ip))
            .await
            .unwrap();
        assert_eq!(dht.bound_ip(), Some(local_ip));
        assert!(!dht.has_ipv6(), "IPv4 strict bind must not open IPv6 DHT");
        assert!(dht.local_port() > 0);
        dht.shutdown();

        let (tx, _rx) = mpsc::channel(8);
        let utp = UtpMultiplexer::bind_on(0, Some(local_ip), tx).await.unwrap();
        assert_eq!(utp.bound_ip(), Some(local_ip));
        assert!(utp.local_port() > 0);
        utp.shutdown();

        let client = TrackerClient::new();
        let params = AnnounceParams {
            info_hash: [0x11; 20],
            peer_id: [0x22; 20],
            port: 6881,
            uploaded: 0,
            downloaded: 0,
            left: 1024,
            num_want: 10,
            event: AnnounceEvent::Started,
        };
        let err = client
            .announce_with_bind("http://[::1]:1/announce", &params, Some(local_ip))
            .await
            .unwrap_err();
        assert!(!err.to_string().is_empty());
    }
}
