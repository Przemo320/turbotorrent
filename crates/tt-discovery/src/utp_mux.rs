use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use rand::Rng;
use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot, Mutex, Notify};
use tokio::time::timeout;
use tt_proto::{
    build_sack_bitmask, decode_sack_bitmask, seq_less, seq_lte, LedbatController, UtpHeader,
    UtpPacket, UtpType, UTP_EXT_NONE, UTP_HEADER_LEN, UTP_VERSION,
};

const MAX_UTP_PAYLOAD: usize = 1360;
const INITIAL_RTO_MS: u64 = 300;
const MIN_RTO_MS: u64 = 160;
const MAX_RTO_MS: u64 = 4000;
const MAX_RETRIES: u8 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct UtpKey {
    addr: SocketAddr,
    recv_id: u16,
}

#[derive(Clone)]
struct SentPacket {
    pkt_type: UtpType,
    payload: Bytes,
    sent_at: Instant,
    retries: u8,
    sacked: bool,
    dup_acks: u8,
}

struct UtpConnState {
    addr: SocketAddr,
    send_id: u16,
    seq_nr: u16,
    ack_nr: u16,
    ledbat: LedbatController,
    peer_wnd: u32,
    rto_ms: u64,
    in_flight_bytes: usize,
    unacked: BTreeMap<u16, SentPacket>,
    reorder_buf: HashMap<u16, Bytes>,
    peer_fin_seq: Option<u16>,
    local_fin_sent: bool,
    window_notify: Arc<Notify>,
    app_tx: Option<mpsc::UnboundedSender<Bytes>>,
    connected_signal: Option<oneshot::Sender<()>>,
}

impl UtpConnState {
    fn encode_packet(&self, pkt_type: UtpType, seq_nr: u16, now_us: u32, payload: Bytes, sack: Option<Vec<u8>>) -> Bytes {
        let hdr = UtpHeader {
            pkt_type,
            version: UTP_VERSION,
            extension: UTP_EXT_NONE,
            connection_id: if pkt_type == UtpType::Syn {
                self.send_id.wrapping_sub(1)
            } else {
                self.send_id
            },
            timestamp_micros: now_us,
            timestamp_diff_micros: 0,
            wnd_size: self.ledbat.cwnd().max(16_384),
            seq_nr,
            ack_nr: self.ack_nr,
        };
        UtpPacket {
            header: hdr,
            sack,
            payload,
        }
        .encode()
    }
}

/// Complete BEP 29 uTP multiplexer over UDP supporting LEDBAT congestion window,
/// Selective ACK (SACK), RTO retransmissions, fast retransmit, and FIN/RESET lifecycle,
/// exposing standard `DuplexStream` channels compatible with `PeerCodec`.
#[derive(Clone)]
pub struct UtpMultiplexer {
    socket: Arc<UdpSocket>,
    bound_ip: Option<IpAddr>,
    conns: Arc<Mutex<HashMap<UtpKey, UtpConnState>>>,
    start_instant: Instant,
    sim_loss_every_n: Arc<AtomicU32>,
    sim_rx_counter: Arc<AtomicU32>,
    shutdown: Arc<Notify>,
}

impl UtpMultiplexer {
    pub async fn bind(
        port: u16,
        incoming_tx: mpsc::Sender<(DuplexStream, SocketAddr)>,
    ) -> Option<Self> {
        Self::bind_on(port, None, incoming_tx).await
    }

    /// Bind the uTP UDP multiplexer, strictly pinned to `bind_ip` if provided.
    pub async fn bind_on(
        port: u16,
        bind_ip: Option<IpAddr>,
        incoming_tx: mpsc::Sender<(DuplexStream, SocketAddr)>,
    ) -> Option<Self> {
        let socket = match bind_ip {
            Some(ip) => {
                let addr = SocketAddr::new(ip, port);
                match UdpSocket::bind(addr).await {
                    Ok(s) => s,
                    Err(_) => UdpSocket::bind(SocketAddr::new(ip, 0)).await.ok()?,
                }
            }
            None => {
                let addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port));
                match UdpSocket::bind(addr).await {
                    Ok(s) => s,
                    Err(_) => UdpSocket::bind("0.0.0.0:0").await.ok()?,
                }
            }
        };
        let mux = Self {
            socket: Arc::new(socket),
            bound_ip: bind_ip,
            conns: Arc::new(Mutex::new(HashMap::new())),
            start_instant: Instant::now(),
            sim_loss_every_n: Arc::new(AtomicU32::new(0)),
            sim_rx_counter: Arc::new(AtomicU32::new(0)),
            shutdown: Arc::new(Notify::new()),
        };
        mux.spawn_recv_loop(incoming_tx);
        mux.spawn_rto_loop();
        Some(mux)
    }

    pub fn bound_ip(&self) -> Option<IpAddr> {
        self.bound_ip
    }

    pub fn shutdown(&self) {
        self.shutdown.notify_waiters();
    }

    pub fn local_port(&self) -> u16 {
        self.socket.local_addr().map(|a| a.port()).unwrap_or(0)
    }

    /// Test helper: drop every `N`-th incoming `ST_DATA` packet (`0` = disabled).
    pub fn set_simulated_loss_every_n(&self, every_n: u32) {
        self.sim_loss_every_n.store(every_n, Ordering::Relaxed);
    }

    fn now_micros(&self) -> u32 {
        (self.start_instant.elapsed().as_micros() & 0xFFFF_FFFF) as u32
    }

    /// Initiate an outbound uTP connection to `remote_addr` with RTO SYN retransmission.
    pub async fn connect(&self, remote_addr: SocketAddr) -> Option<DuplexStream> {
        let recv_id: u16 = rand::thread_rng().gen_range(1000..=60000);
        let send_id = recv_id.wrapping_add(1);
        let key = UtpKey {
            addr: remote_addr,
            recv_id,
        };

        let (peer_side, engine_side) = duplex(512 * 1024);
        let (app_tx, mut app_rx) = mpsc::unbounded_channel::<Bytes>();
        let (sig_tx, sig_rx) = oneshot::channel();
        let window_notify = Arc::new(Notify::new());

        let syn_pkt = {
            let mut st = UtpConnState {
                addr: remote_addr,
                send_id,
                seq_nr: 2,
                ack_nr: 0,
                ledbat: LedbatController::new(),
                peer_wnd: 262_144,
                rto_ms: INITIAL_RTO_MS,
                in_flight_bytes: 0,
                unacked: BTreeMap::new(),
                reorder_buf: HashMap::new(),
                peer_fin_seq: None,
                local_fin_sent: false,
                window_notify: Arc::clone(&window_notify),
                app_tx: Some(app_tx),
                connected_signal: Some(sig_tx),
            };
            let pkt = st.encode_packet(UtpType::Syn, 1, self.now_micros(), Bytes::new(), None);
            st.unacked.insert(
                1,
                SentPacket {
                    pkt_type: UtpType::Syn,
                    payload: Bytes::new(),
                    sent_at: Instant::now(),
                    retries: 0,
                    sacked: false,
                    dup_acks: 0,
                },
            );
            self.conns.lock().await.insert(key, st);
            pkt
        };

        if self.socket.send_to(&syn_pkt, remote_addr).await.is_err() {
            self.conns.lock().await.remove(&key);
            return None;
        }

        if timeout(Duration::from_millis(2500), sig_rx).await.is_err() {
            self.conns.lock().await.remove(&key);
            return None;
        }

        self.spawn_stream_pump(key, peer_side, &mut app_rx);
        Some(engine_side)
    }

    fn spawn_stream_pump(
        &self,
        key: UtpKey,
        peer_side: DuplexStream,
        app_rx: &mut mpsc::UnboundedReceiver<Bytes>,
    ) {
        let (mut rd, mut wr) = tokio::io::split(peer_side);
        let sock = Arc::clone(&self.socket);
        let conns = Arc::clone(&self.conns);
        let start = self.start_instant;

        // Drain ordered uTP payloads into DuplexStream and close cleanly on EOF/FIN
        let mut moved_rx = std::mem::replace(app_rx, mpsc::unbounded_channel().1);
        tokio::spawn(async move {
            while let Some(chunk) = moved_rx.recv().await {
                if wr.write_all(&chunk).await.is_err() {
                    break;
                }
            }
            let _ = wr.shutdown().await;
        });

        // Pump outbound Peer Wire bytes from DuplexStream under LEDBAT cwnd pacing
        tokio::spawn(async move {
            let mut buf = [0u8; MAX_UTP_PAYLOAD];
            loop {
                match rd.read(&mut buf).await {
                    Ok(0) | Err(_) => {
                        let fin_pkt = {
                            let mut guard = conns.lock().await;
                            if let Some(st) = guard.get_mut(&key) {
                                st.local_fin_sent = true;
                                let seq = st.seq_nr;
                                st.seq_nr = st.seq_nr.wrapping_add(1);
                                let now_us = (start.elapsed().as_micros() & 0xFFFF_FFFF) as u32;
                                let pkt = st.encode_packet(
                                    UtpType::Fin,
                                    seq,
                                    now_us,
                                    Bytes::new(),
                                    None,
                                );
                                st.unacked.insert(
                                    seq,
                                    SentPacket {
                                        pkt_type: UtpType::Fin,
                                        payload: Bytes::new(),
                                        sent_at: Instant::now(),
                                        retries: 0,
                                        sacked: false,
                                        dup_acks: 0,
                                    },
                                );
                                Some((pkt, st.addr))
                            } else {
                                None
                            }
                        };
                        if let Some((pkt, addr)) = fin_pkt {
                            let _ = sock.send_to(&pkt, addr).await;
                        }
                        break;
                    }
                    Ok(n) => {
                        let payload = Bytes::copy_from_slice(&buf[..n]);
                        loop {
                            let wait_notify = {
                                let mut guard = conns.lock().await;
                                let Some(st) = guard.get_mut(&key) else {
                                    return;
                                };
                                let eff_wnd = (st.ledbat.cwnd() as usize)
                                    .min(st.peer_wnd.max(4096) as usize)
                                    .max(MAX_UTP_PAYLOAD * 2);
                                if st.in_flight_bytes + n <= eff_wnd && st.unacked.len() < 256 {
                                    let seq = st.seq_nr;
                                    st.seq_nr = st.seq_nr.wrapping_add(1);
                                    st.in_flight_bytes += n;
                                    let now_us = (start.elapsed().as_micros() & 0xFFFF_FFFF) as u32;
                                    let pkt = st.encode_packet(
                                        UtpType::Data,
                                        seq,
                                        now_us,
                                        payload.clone(),
                                        None,
                                    );
                                    let dest = st.addr;
                                    st.unacked.insert(
                                        seq,
                                        SentPacket {
                                            pkt_type: UtpType::Data,
                                            payload: payload.clone(),
                                            sent_at: Instant::now(),
                                            retries: 0,
                                            sacked: false,
                                            dup_acks: 0,
                                        },
                                    );
                                    drop(guard);
                                    if sock.send_to(&pkt, dest).await.is_err() {
                                        return;
                                    }
                                    break;
                                }
                                Arc::clone(&st.window_notify)
                            };
                            let _ = timeout(Duration::from_millis(40), wait_notify.notified()).await;
                        }
                    }
                }
            }
        });
    }

    fn spawn_rto_loop(&self) {
        let mux = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(50));
            loop {
                tokio::select! {
                    _ = mux.shutdown.notified() => {
                        mux.conns.lock().await.clear();
                        break;
                    }
                    _ = tick.tick() => {}
                }
                let now_us = mux.now_micros();
                let mut to_send: Vec<(Bytes, SocketAddr)> = Vec::new();
                let mut to_drop: Vec<UtpKey> = Vec::new();

                {
                    let mut guard = mux.conns.lock().await;
                    let now = Instant::now();
                    for (&key, st) in guard.iter_mut() {
                        let rto = Duration::from_millis(st.rto_ms);
                        let mut lost_any = false;
                        let mut exceeded = false;

                        let timed_out_seqs: Vec<u16> = st
                            .unacked
                            .iter()
                            .filter(|(_, p)| !p.sacked && now.duration_since(p.sent_at) >= rto)
                            .map(|(&s, _)| s)
                            .collect();

                        for seq in timed_out_seqs {
                            let (pkt_type, payload, retries_after) = {
                                let Some(pkt) = st.unacked.get_mut(&seq) else {
                                    continue;
                                };
                                pkt.retries = pkt.retries.saturating_add(1);
                                pkt.sent_at = now;
                                (pkt.pkt_type, pkt.payload.clone(), pkt.retries)
                            };
                            if retries_after > MAX_RETRIES {
                                exceeded = true;
                                break;
                            }
                            if st.local_fin_sent
                                && pkt_type == UtpType::Fin
                                && retries_after > 3
                            {
                                exceeded = true;
                                break;
                            }
                            let wire = UtpPacket {
                                header: UtpHeader {
                                    pkt_type,
                                    version: UTP_VERSION,
                                    extension: UTP_EXT_NONE,
                                    connection_id: if pkt_type == UtpType::Syn {
                                        st.send_id.wrapping_sub(1)
                                    } else {
                                        st.send_id
                                    },
                                    timestamp_micros: now_us,
                                    timestamp_diff_micros: 0,
                                    wnd_size: st.ledbat.cwnd().max(16_384),
                                    seq_nr: seq,
                                    ack_nr: st.ack_nr,
                                },
                                sack: None,
                                payload,
                            }
                            .encode();
                            to_send.push((wire, st.addr));
                            lost_any = true;
                        }

                        if exceeded {
                            let rst = st.encode_packet(
                                UtpType::Reset,
                                st.seq_nr,
                                now_us,
                                Bytes::new(),
                                None,
                            );
                            to_send.push((rst, st.addr));
                            to_drop.push(key);
                        } else if lost_any {
                            st.ledbat.on_loss();
                            st.rto_ms = (st.rto_ms.saturating_mul(2)).clamp(MIN_RTO_MS, MAX_RTO_MS);
                            st.window_notify.notify_waiters();
                        }
                    }

                    for k in to_drop {
                        guard.remove(&k);
                    }
                }

                for (wire, dest) in to_send {
                    let _ = mux.socket.send_to(&wire, dest).await;
                }
            }
        });
    }

    fn spawn_recv_loop(&self, incoming_tx: mpsc::Sender<(DuplexStream, SocketAddr)>) {
        let mux = self.clone();
        tokio::spawn(async move {
            let mut buf = [0u8; 4096];
            loop {
                let (n, from) = tokio::select! {
                    _ = mux.shutdown.notified() => break,
                    res = mux.socket.recv_from(&mut buf) => match res {
                        Ok(v) => v,
                        Err(_) => break,
                    }
                };
                if n < UTP_HEADER_LEN {
                    continue;
                }
                let Ok(pkt) = UtpPacket::decode(&buf[..n]) else {
                    continue;
                };
                let hdr = pkt.header;

                let loss_n = mux.sim_loss_every_n.load(Ordering::Relaxed);
                if loss_n > 0 && hdr.pkt_type == UtpType::Data {
                    let c = mux.sim_rx_counter.fetch_add(1, Ordering::Relaxed);
                    if (c + 1).is_multiple_of(loss_n) {
                        continue;
                    }
                }

                let now_us = mux.now_micros();
                let payload = pkt.payload;

                match hdr.pkt_type {
                    UtpType::Syn => {
                        let recv_id = hdr.connection_id.wrapping_add(1);
                        let send_id = hdr.connection_id;
                        let key = UtpKey { addr: from, recv_id };

                        let mut created_stream = None;
                        {
                            let mut guard = mux.conns.lock().await;
                            if let std::collections::hash_map::Entry::Vacant(e) = guard.entry(key) {
                                let (peer_side, engine_side) = duplex(512 * 1024);
                                let (app_tx, app_rx) = mpsc::unbounded_channel::<Bytes>();
                                e.insert(UtpConnState {
                                    addr: from,
                                    send_id,
                                    seq_nr: 2,
                                    ack_nr: hdr.seq_nr,
                                    ledbat: LedbatController::new(),
                                    peer_wnd: hdr.wnd_size.max(65_536),
                                    rto_ms: INITIAL_RTO_MS,
                                    in_flight_bytes: 0,
                                    unacked: BTreeMap::new(),
                                    reorder_buf: HashMap::new(),
                                    peer_fin_seq: None,
                                    local_fin_sent: false,
                                    window_notify: Arc::new(Notify::new()),
                                    app_tx: Some(app_tx),
                                    connected_signal: None,
                                });
                                created_stream = Some((peer_side, engine_side, app_rx));
                            }
                        }

                        if let Some((peer_side, engine_side, mut app_rx)) = created_stream {
                            mux.spawn_stream_pump(key, peer_side, &mut app_rx);
                            let _ = incoming_tx.send((engine_side, from)).await;
                        }

                        let ack = UtpHeader {
                            pkt_type: UtpType::State,
                            version: UTP_VERSION,
                            extension: 0,
                            connection_id: send_id,
                            timestamp_micros: now_us,
                            timestamp_diff_micros: now_us.wrapping_sub(hdr.timestamp_micros),
                            wnd_size: 262_144,
                            seq_nr: 1,
                            ack_nr: hdr.seq_nr,
                        };
                        let _ = mux.socket.send_to(&ack.encode(), from).await;
                    }
                    UtpType::State => {
                        let key = UtpKey {
                            addr: from,
                            recv_id: hdr.connection_id,
                        };
                        let mut fast_retransmits: Vec<(Bytes, SocketAddr)> = Vec::new();
                        let mut remove_done = false;
                        {
                            let mut guard = mux.conns.lock().await;
                            if let Some(st) = guard.get_mut(&key) {
                                st.peer_wnd = hdr.wnd_size.max(4096);
                                if let Some(sig) = st.connected_signal.take() {
                                    st.ack_nr = hdr.seq_nr;
                                    let _ = sig.send(());
                                }

                                let acked_keys: Vec<u16> = st
                                    .unacked
                                    .keys()
                                    .copied()
                                    .filter(|&s| seq_lte(s, hdr.ack_nr))
                                    .collect();
                                let mut acked_bytes = 0usize;
                                let mut sample_rtt_ms = None;
                                for k in acked_keys {
                                    if let Some(p) = st.unacked.remove(&k) {
                                        acked_bytes += p.payload.len();
                                        st.in_flight_bytes =
                                            st.in_flight_bytes.saturating_sub(p.payload.len());
                                        if p.retries == 0 {
                                            sample_rtt_ms =
                                                Some(p.sent_at.elapsed().as_millis() as u64);
                                        }
                                    }
                                }
                                if let Some(rtt) = sample_rtt_ms {
                                    let target_rto = rtt.saturating_mul(2).clamp(MIN_RTO_MS, MAX_RTO_MS);
                                    st.rto_ms = (st.rto_ms * 3 + target_rto) / 4;
                                }
                                if acked_bytes > 0 {
                                    st.ledbat.on_ack(
                                        acked_bytes,
                                        hdr.timestamp_diff_micros.min(500_000),
                                    );
                                }

                                // Handle BEP 29 SACK bitmask and fast-retransmit missing gaps
                                if let Some(ref mask) = pkt.sack {
                                    let sacked_seqs = decode_sack_bitmask(hdr.ack_nr, mask);
                                    let mut highest_sacked = hdr.ack_nr;
                                    for s in sacked_seqs {
                                        if let Some(sp) = st.unacked.get_mut(&s) {
                                            if !sp.sacked {
                                                sp.sacked = true;
                                                st.in_flight_bytes = st
                                                    .in_flight_bytes
                                                    .saturating_sub(sp.payload.len());
                                            }
                                        }
                                        if seq_less(highest_sacked, s) {
                                            highest_sacked = s;
                                        }
                                    }

                                    let gap_keys: Vec<u16> = st
                                        .unacked
                                        .keys()
                                        .copied()
                                        .filter(|&s| {
                                            seq_less(hdr.ack_nr, s) && seq_less(s, highest_sacked)
                                        })
                                        .collect();
                                    let mut did_fast_retransmit = false;
                                    for gk in gap_keys {
                                        let resend = {
                                            let Some(gp) = st.unacked.get_mut(&gk) else {
                                                continue;
                                            };
                                            if gp.sacked {
                                                continue;
                                            }
                                            gp.dup_acks = gp.dup_acks.saturating_add(1);
                                            if gp.dup_acks >= 2
                                                && gp.sent_at.elapsed() >= Duration::from_millis(40)
                                            {
                                                gp.dup_acks = 0;
                                                gp.retries = gp.retries.saturating_add(1);
                                                gp.sent_at = Instant::now();
                                                Some((gp.pkt_type, gp.payload.clone()))
                                            } else {
                                                None
                                            }
                                        };
                                        if let Some((pt, pl)) = resend {
                                            let wire = st.encode_packet(pt, gk, now_us, pl, None);
                                            fast_retransmits.push((wire, st.addr));
                                            did_fast_retransmit = true;
                                        }
                                    }
                                    if did_fast_retransmit {
                                        st.ledbat.on_loss();
                                    }
                                }

                                st.window_notify.notify_waiters();
                                if st.local_fin_sent && st.unacked.is_empty() && st.app_tx.is_none()
                                {
                                    remove_done = true;
                                }
                            }
                            if remove_done {
                                guard.remove(&key);
                            }
                        }
                        for (wire, dest) in fast_retransmits {
                            let _ = mux.socket.send_to(&wire, dest).await;
                        }
                    }
                    UtpType::Data | UtpType::Fin => {
                        let key = UtpKey {
                            addr: from,
                            recv_id: hdr.connection_id,
                        };
                        let ack_pkt = {
                            let mut guard = mux.conns.lock().await;
                            if let Some(st) = guard.get_mut(&key) {
                                let expected = st.ack_nr.wrapping_add(1);
                                if hdr.pkt_type == UtpType::Fin {
                                    st.peer_fin_seq = Some(hdr.seq_nr);
                                }
                                if hdr.seq_nr == expected {
                                    if !payload.is_empty() {
                                        if let Some(ref tx) = st.app_tx {
                                            let _ = tx.send(payload);
                                        }
                                    }
                                    st.ack_nr = hdr.seq_nr;
                                    // Flush contiguous packets from reorder buffer
                                    loop {
                                        let next = st.ack_nr.wrapping_add(1);
                                        if Some(next) == st.peer_fin_seq {
                                            st.ack_nr = next;
                                            st.app_tx = None;
                                            break;
                                        }
                                        if let Some(buffered) = st.reorder_buf.remove(&next) {
                                            if !buffered.is_empty() {
                                                if let Some(ref tx) = st.app_tx {
                                                    let _ = tx.send(buffered);
                                                }
                                            }
                                            st.ack_nr = next;
                                        } else {
                                            break;
                                        }
                                    }
                                } else if seq_less(expected, hdr.seq_nr)
                                    && st.reorder_buf.len() < 512
                                {
                                    st.reorder_buf.entry(hdr.seq_nr).or_insert(payload);
                                }

                                if Some(st.ack_nr) == st.peer_fin_seq {
                                    st.app_tx = None;
                                }

                                let sack_mask = if !st.reorder_buf.is_empty() {
                                    build_sack_bitmask(st.ack_nr, st.reorder_buf.keys().copied())
                                } else {
                                    None
                                };

                                Some(
                                    UtpPacket {
                                        header: UtpHeader {
                                            pkt_type: UtpType::State,
                                            version: UTP_VERSION,
                                            extension: UTP_EXT_NONE,
                                            connection_id: st.send_id,
                                            timestamp_micros: now_us,
                                            timestamp_diff_micros: now_us
                                                .wrapping_sub(hdr.timestamp_micros),
                                            wnd_size: st.ledbat.cwnd().max(65_536),
                                            seq_nr: st.seq_nr,
                                            ack_nr: st.ack_nr,
                                        },
                                        sack: sack_mask,
                                        payload: Bytes::new(),
                                    }
                                    .encode(),
                                )
                            } else {
                                None
                            }
                        };
                        if let Some(ack) = ack_pkt {
                            let _ = mux.socket.send_to(&ack, from).await;
                        }
                    }
                    UtpType::Reset => {
                        let key = UtpKey {
                            addr: from,
                            recv_id: hdr.connection_id,
                        };
                        mux.conns.lock().await.remove(&key);
                    }
                }
            }
        });
    }
}
