use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Arc;

use tokio::net::UdpSocket;
use tokio::sync::{mpsc, Notify};

pub const LPD_MULTICAST_V4: Ipv4Addr = Ipv4Addr::new(239, 192, 152, 143);
pub const LPD_PORT: u16 = 6771;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LpdAnnounce {
    pub info_hash: [u8; 20],
    pub port: u16,
}

/// BEP 14 Local Peer Discovery (LAN multicast `239.192.152.143:6771`).
#[derive(Clone)]
pub struct LpdService {
    socket: Option<Arc<UdpSocket>>,
    shutdown: Option<Arc<Notify>>,
}

impl LpdService {
    pub async fn start(on_peer: mpsc::Sender<([u8; 20], SocketAddr)>) -> Self {
        Self::start_on(None, on_peer).await
    }

    pub async fn start_on(
        bind_ip: Option<IpAddr>,
        on_peer: mpsc::Sender<([u8; 20], SocketAddr)>,
    ) -> Self {
        let v4_if = match bind_ip {
            None => Ipv4Addr::UNSPECIFIED,
            Some(IpAddr::V4(v4)) => v4,
            Some(IpAddr::V6(_)) => {
                return Self {
                    socket: None,
                    shutdown: None,
                }
            }
        };
        let std_sock = match std::net::UdpSocket::bind(SocketAddrV4::new(v4_if, LPD_PORT))
            .or_else(|_| std::net::UdpSocket::bind(SocketAddrV4::new(v4_if, 0)))
        {
            Ok(s) => s,
            Err(_) => {
                return Self {
                    socket: None,
                    shutdown: None,
                }
            }
        };
        let _ = std_sock.set_nonblocking(true);
        let _ = std_sock.join_multicast_v4(&LPD_MULTICAST_V4, &v4_if);
        let _ = std_sock.set_multicast_loop_v4(false);

        let Ok(sock) = UdpSocket::from_std(std_sock) else {
            return Self {
                socket: None,
                shutdown: None,
            };
        };
        let sock = Arc::new(sock);
        let rx_sock = Arc::clone(&sock);
        let shutdown = Arc::new(Notify::new());
        let rx_shutdown = Arc::clone(&shutdown);

        tokio::spawn(async move {
            let mut buf = [0u8; 2048];
            loop {
                let (n, from) = tokio::select! {
                    _ = rx_shutdown.notified() => break,
                    res = rx_sock.recv_from(&mut buf) => match res {
                        Ok(v) => v,
                        Err(_) => break,
                    }
                };
                let text = String::from_utf8_lossy(&buf[..n]);
                if let Some(ann) = parse_lpd_packet(&text) {
                    if let IpAddr::V4(v4) = from.ip() {
                        if !v4.is_unspecified() && ann.port > 0 {
                            let peer_addr = SocketAddr::new(IpAddr::V4(v4), ann.port);
                            let _ = on_peer.send((ann.info_hash, peer_addr)).await;
                        }
                    }
                }
            }
        });

        Self {
            socket: Some(sock),
            shutdown: Some(shutdown),
        }
    }

    pub fn shutdown(&self) {
        if let Some(ref s) = self.shutdown {
            s.notify_waiters();
        }
    }

    pub async fn announce_torrent(&self, info_hash: [u8; 20], listen_port: u16) {
        let Some(ref sock) = self.socket else {
            return;
        };
        let pkt = format_lpd_packet(&info_hash, listen_port);
        let _ = sock
            .send_to(
                pkt.as_bytes(),
                SocketAddr::V4(SocketAddrV4::new(LPD_MULTICAST_V4, LPD_PORT)),
            )
            .await;
    }
}

pub fn format_lpd_packet(info_hash: &[u8; 20], port: u16) -> String {
    let hex_hash = hex::encode(info_hash).to_ascii_uppercase();
    format!(
        "BT-SEARCH * HTTP/1.1\r\nHost: {LPD_MULTICAST_V4}:{LPD_PORT}\r\nPort: {port}\r\nInfohash: {hex_hash}\r\n\r\n"
    )
}

pub fn parse_lpd_packet(packet: &str) -> Option<LpdAnnounce> {
    if !packet.starts_with("BT-SEARCH ") {
        return None;
    }
    let mut port: Option<u16> = None;
    let mut info_hash: Option<[u8; 20]> = None;

    for line in packet.lines() {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once(':') {
            if k.eq_ignore_ascii_case("port") {
                port = v.trim().parse::<u16>().ok().filter(|&p| p > 0);
            } else if k.eq_ignore_ascii_case("infohash") {
                if let Ok(bytes) = hex::decode(v.trim()) {
                    if bytes.len() == 20 {
                        let mut arr = [0u8; 20];
                        arr.copy_from_slice(&bytes);
                        info_hash = Some(arr);
                    }
                }
            }
        }
    }

    Some(LpdAnnounce {
        info_hash: info_hash?,
        port: port?,
    })
}
