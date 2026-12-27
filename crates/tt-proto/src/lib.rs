pub mod metainfo;
pub mod mse;
pub mod utp;
pub mod wire;

pub use metainfo::*;
pub use mse::*;
pub use utp::*;
pub use wire::*;

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::{Bytes, BytesMut};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio_util::codec::{Decoder, Encoder};
    use tt_bencode::BOwned;

    #[test]
    fn test_single_and_multi_file_torrent_parsing() {
        let torrent_bytes = TorrentMeta::build_torrent_bytes(
            "ubuntu.iso",
            16384,
            &[(&[], &[0xABu8; 40_000])],
            &["http://tracker.local/announce", "udp://tracker.local:6969"],
            &["https://mirror.local/ubuntu.iso"],
        );
        let meta = TorrentMeta::from_torrent_bytes(&torrent_bytes).unwrap();
        assert_eq!(meta.name, "ubuntu.iso");
        assert!(!meta.is_multi_file);
        assert_eq!(meta.total_length, 40_000);
        assert_eq!(meta.num_pieces(), 3);
        assert_eq!(meta.piece_size(0), 16384);
        assert_eq!(meta.piece_size(2), 7232);
        assert_eq!(meta.trackers.len(), 2);
        assert_eq!(meta.web_seeds, vec!["https://mirror.local/ubuntu.iso"]);

        let multi_bytes = TorrentMeta::build_torrent_bytes(
            "album",
            16384,
            &[
                (&["cd1", "track1.flac"], &[1u8; 10_000]),
                (&["cd1", "track2.flac"], &[2u8; 12_000]),
            ],
            &["http://tracker.local/announce"],
            &[],
        );
        let mmeta = TorrentMeta::from_torrent_bytes(&multi_bytes).unwrap();
        assert!(mmeta.is_multi_file);
        assert_eq!(mmeta.files.len(), 2);
        assert_eq!(mmeta.files[1].offset, 10_000);
        assert_eq!(mmeta.total_length, 22_000);
    }

    #[test]
    fn test_bep52_v2_file_tree_and_merkle_root() {
        let file_bytes = vec![0x5Eu8; 40_000];
        let root_hash = compute_merkle_root_16k(&file_bytes);

        let mut bad_bytes = file_bytes.clone();
        bad_bytes[20_000] ^= 0xFF;
        assert_ne!(compute_merkle_root_16k(&bad_bytes), root_hash);

        let mut leaf_meta = BOwned::dict();
        leaf_meta.insert("length", BOwned::Int(file_bytes.len() as i64));
        leaf_meta.insert("pieces root", BOwned::Bytes(root_hash.to_vec()));

        let mut file_node = BOwned::dict();
        file_node.insert("", leaf_meta);

        let mut tree = BOwned::dict();
        tree.insert("movie.mkv", file_node);

        let mut info = BOwned::dict();
        info.insert("name", BOwned::str("v2_pkg"));
        info.insert("piece length", BOwned::Int(65536));
        info.insert("meta version", BOwned::Int(2));
        info.insert("file tree", tree);

        let mut root = BOwned::dict();
        root.insert("info", info);

        let meta = TorrentMeta::from_torrent_bytes(&root.encode()).unwrap();
        assert_eq!(meta.meta_version, 2);
        assert_eq!(meta.files.len(), 1);
        assert_eq!(meta.files[0].pieces_root, Some(root_hash));
        assert!(meta.verify_piece_bytes(0, &file_bytes));
        assert!(!meta.verify_piece_bytes(0, &bad_bytes));
    }

    #[tokio::test]
    async fn test_mse_dh768_and_encrypted_peer_stream_loopback() {
        let info_hash = [0x42u8; 20];
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let srv = tokio::spawn(async move {
            let (sock, _) = listener.accept().await.unwrap();
            let (mut pstream, detected_hash) =
                accept_plain_or_mse(sock, &[info_hash]).await.unwrap();
            assert_eq!(detected_hash, Some(info_hash));
            let mut buf = [0u8; 11];
            pstream.read_exact(&mut buf).await.unwrap();
            assert_eq!(&buf, b"turbo-mse!!");
            pstream.write_all(b"ack-mse!").await.unwrap();
            pstream.flush().await.unwrap();
        });

        let sock = TcpStream::connect(addr).await.unwrap();
        let mut client = connect_mse(sock, info_hash).await.unwrap();
        client.write_all(b"turbo-mse!!").await.unwrap();
        client.flush().await.unwrap();
        let mut resp = [0u8; 8];
        client.read_exact(&mut resp).await.unwrap();
        assert_eq!(&resp, b"ack-mse!");
        srv.await.unwrap();
    }

    #[test]
    fn test_utp_header_ledbat_and_holepunch() {
        let hdr = UtpHeader {
            pkt_type: UtpType::Data,
            version: UTP_VERSION,
            extension: 0,
            connection_id: 1234,
            timestamp_micros: 55_000,
            timestamp_diff_micros: 12_000,
            wnd_size: 262_144,
            seq_nr: 7,
            ack_nr: 6,
        };
        let dec = UtpHeader::decode(&hdr.encode()).unwrap();
        assert_eq!(hdr, dec);

        let mut ledbat = LedbatController::new();
        let cwnd_initial = ledbat.cwnd();
        // Low delay grows cwnd
        ledbat.on_ack(16_384, 15_000);
        let cwnd_grown = ledbat.cwnd();
        assert!(cwnd_grown > cwnd_initial);
        // Queuing delay jump above 100ms shrinks cwnd
        ledbat.on_ack(16_384, 250_000);
        assert!(ledbat.cwnd() < cwnd_grown);

        let hp = UtHolepunchMsg::Connect("127.0.0.1:51413".parse().unwrap());
        assert_eq!(UtHolepunchMsg::decode(&hp.encode()).unwrap(), hp);
    }

    #[test]
    fn test_magnet_hex_and_base32() {
        let hex_hash = "0123456789abcdef0123456789abcdef01234567";
        let uri = format!(
            "magnet:?xt=urn:btih:{hex_hash}&dn=Arch+Linux&tr=udp%3A%2F%2Ftracker.opentrackr.org%3A1337&ws=https%3A%2F%2Fseed.example.com%2Farch.iso"
        );
        let m = MagnetUri::parse(&uri).unwrap();
        assert_eq!(m.info_hash_hex(), hex_hash);
        assert_eq!(m.display_name.as_deref(), Some("Arch Linux"));
        assert_eq!(m.trackers.len(), 1);
        assert_eq!(m.web_seeds.len(), 1);

        let m32 = MagnetUri::parse("magnet:?xt=urn:btih:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA").unwrap();
        assert_eq!(m32.info_hash, [0u8; 20]);
    }

    #[test]
    fn test_peer_wire_codec_and_extensions() {
        let hs = Handshake::new([0x11; 20], [0x22; 20]);
        assert!(hs.supports_extensions());
        assert!(hs.supports_fast());
        let decoded_hs = Handshake::from_bytes(&hs.to_bytes()).unwrap();
        assert_eq!(hs, decoded_hs);

        let mut codec = PeerCodec;
        let mut buf = BytesMut::new();

        let messages = vec![
            PeerMessage::KeepAlive,
            PeerMessage::Unchoke,
            PeerMessage::Interested,
            PeerMessage::Have(42),
            PeerMessage::HaveAll,
            PeerMessage::AllowedFast(7),
            PeerMessage::Request {
                index: 1,
                begin: 16384,
                length: 16384,
            },
            PeerMessage::Piece {
                index: 1,
                begin: 0,
                block: Bytes::from_static(b"turbo-payload"),
            },
            PeerMessage::Cancel {
                index: 1,
                begin: 16384,
                length: 16384,
            },
            PeerMessage::Extended {
                ext_id: 0,
                payload: ExtendedHandshake::local_default(Some(32768), 6881).encode(),
            },
        ];

        for msg in &messages {
            codec.encode(msg.clone(), &mut buf).unwrap();
        }

        for expected in &messages {
            let actual = codec.decode(&mut buf).unwrap().unwrap();
            assert_eq!(&actual, expected);
        }
        assert!(buf.is_empty());
    }

    #[test]
    fn test_ut_metadata_and_pex_roundtrip() {
        let meta_msg = UtMetadataMsg::Data {
            piece: 0,
            total_size: 4,
            block: Bytes::from_static(b"abcd"),
        };
        let encoded = meta_msg.encode();
        let decoded = UtMetadataMsg::decode(&encoded).unwrap();
        assert_eq!(meta_msg, decoded);

        let pex = UtPexMsg {
            added: vec!["192.168.1.10:51413".parse().unwrap()],
            dropped: vec!["10.0.0.5:6881".parse().unwrap()],
        };
        let pex_dec = UtPexMsg::decode(&pex.encode()).unwrap();
        assert_eq!(pex, pex_dec);
    }

    #[test]
    fn test_bitfield() {
        let mut bf = BitField::new_empty(10);
        assert!(!bf.has(0));
        assert!(bf.set(0, true));
        assert!(bf.set(9, true));
        assert_eq!(bf.count_ones(), 2);
        let bf2 = BitField::from_wire(bf.as_bytes(), 10);
        assert!(bf2.has(0));
        assert!(bf2.has(9));
        assert!(!bf2.has(5));
    }

    #[test]
    fn test_create_torrent_v1_v2_hybrid_from_path() {
        let tmp = std::env::temp_dir().join(format!(
            "tt_create_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let folder = tmp.join("my_release");
        std::fs::create_dir_all(folder.join("sub")).unwrap();
        let d1: Vec<u8> = (0..25_000u32).map(|i| (i % 251) as u8).collect();
        let d2: Vec<u8> = (0..22_000u32).map(|i| ((i * 3) % 247) as u8).collect();
        std::fs::write(folder.join("readme.txt"), &d1).unwrap();
        std::fs::write(folder.join("sub").join("data.bin"), &d2).unwrap();

        for fmt in [TorrentFormat::V1, TorrentFormat::V2, TorrentFormat::Hybrid] {
            let spec = CreateTorrentSpec {
                source_path: folder.clone(),
                piece_length: 16_384,
                format: fmt,
                trackers: vec!["udp://tracker.local:6969/announce".into()],
                web_seeds: Vec::new(),
                is_private: true,
                comment: Some("TurboTorrent Test".into()),
            };
            let (raw, meta) = create_torrent_from_path(&spec).unwrap();
            let reparsed = TorrentMeta::from_torrent_bytes(&raw).unwrap();
            assert_eq!(reparsed.name, "my_release");
            assert_eq!(reparsed.files.len(), 2);
            assert_eq!(reparsed.total_length, 47_000);
            assert!(reparsed.is_private);
            assert_eq!(meta.info_hash, reparsed.info_hash);
            if fmt != TorrentFormat::V1 {
                assert_eq!(reparsed.meta_version, 2);
                assert!(reparsed.info_hash_v2.is_some());
            }
        }

        // Verify single-file V2 Merkle integrity (valid + tampered)
        let single_spec = CreateTorrentSpec {
            source_path: folder.join("readme.txt"),
            piece_length: 16_384,
            format: TorrentFormat::V2,
            trackers: Vec::new(),
            web_seeds: Vec::new(),
            is_private: false,
            comment: None,
        };
        let (raw_s, _) = create_torrent_from_path(&single_spec).unwrap();
        let meta_s = TorrentMeta::from_torrent_bytes(&raw_s).unwrap();
        assert!(meta_s.verify_piece_bytes(0, &d1[..16_384]));
        assert!(meta_s.verify_piece_bytes(1, &d1[16_384..]));
        let mut corrupt = d1[..16_384].to_vec();
        corrupt[100] ^= 0xFF;
        assert!(!meta_s.verify_piece_bytes(0, &corrupt));

        // Pure v2 without piece_layers (e.g. from_info_bytes) must NOT blindly return true for multi-piece files
        let info_only_v2 = TorrentMeta::from_info_bytes(
            meta_s.raw_info.as_ref(),
            Some(meta_s.info_hash),
            Vec::new(),
            Vec::new(),
        )
        .unwrap();
        assert!(!info_only_v2.verify_piece_bytes(0, &d1[..16_384]));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn test_mse_over_duplex_stream_utp_compatible() {
        let info_hash = [0x99u8; 20];
        let (a, b) = tokio::io::duplex(64 * 1024);
        let srv = tokio::spawn(async move {
            let (mut s, detected) = accept_plain_or_mse(b, &[info_hash]).await.unwrap();
            assert_eq!(detected, Some(info_hash));
            let mut buf = [0u8; 6];
            s.read_exact(&mut buf).await.unwrap();
            assert_eq!(&buf, b"utpmse");
            s.write_all(b"ok!").await.unwrap();
            s.flush().await.unwrap();
        });
        let mut client = connect_mse(a, info_hash).await.unwrap();
        client.write_all(b"utpmse").await.unwrap();
        client.flush().await.unwrap();
        let mut ack = [0u8; 3];
        client.read_exact(&mut ack).await.unwrap();
        assert_eq!(&ack, b"ok!");
        srv.await.unwrap();
    }
}
