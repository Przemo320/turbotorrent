use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use bytes::{BufMut, Bytes, BytesMut};

use crate::metainfo::ProtoError;

pub const UTP_VERSION: u8 = 1;
pub const UTP_HEADER_LEN: usize = 20;
pub const LEDBAT_TARGET_DELAY_US: u32 = 100_000; // 100 ms BEP 29 target
pub const UTP_EXT_NONE: u8 = 0;
pub const UTP_EXT_SACK: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum UtpType {
    Data = 0,
    Fin = 1,
    State = 2,
    Reset = 3,
    Syn = 4,
}

impl UtpType {
    pub fn from_nibble(n: u8) -> Result<Self, ProtoError> {
        match n {
            0 => Ok(UtpType::Data),
            1 => Ok(UtpType::Fin),
            2 => Ok(UtpType::State),
            3 => Ok(UtpType::Reset),
            4 => Ok(UtpType::Syn),
            other => Err(ProtoError::Wire(format!("invalid uTP packet type {other}"))),
        }
    }
}

/// BEP 29 20-byte uTP packet header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UtpHeader {
    pub pkt_type: UtpType,
    pub version: u8,
    pub extension: u8,
    pub connection_id: u16,
    pub timestamp_micros: u32,
    pub timestamp_diff_micros: u32,
    pub wnd_size: u32,
    pub seq_nr: u16,
    pub ack_nr: u16,
}

impl UtpHeader {
    pub fn encode(&self) -> [u8; UTP_HEADER_LEN] {
        let mut out = [0u8; UTP_HEADER_LEN];
        out[0] = ((self.pkt_type as u8) << 4) | (self.version & 0x0F);
        out[1] = self.extension;
        out[2..4].copy_from_slice(&self.connection_id.to_be_bytes());
        out[4..8].copy_from_slice(&self.timestamp_micros.to_be_bytes());
        out[8..12].copy_from_slice(&self.timestamp_diff_micros.to_be_bytes());
        out[12..16].copy_from_slice(&self.wnd_size.to_be_bytes());
        out[16..18].copy_from_slice(&self.seq_nr.to_be_bytes());
        out[18..20].copy_from_slice(&self.ack_nr.to_be_bytes());
        out
    }

    pub fn decode(raw: &[u8]) -> Result<Self, ProtoError> {
        if raw.len() < UTP_HEADER_LEN {
            return Err(ProtoError::Wire("uTP packet shorter than 20 bytes".into()));
        }
        let pkt_type = UtpType::from_nibble(raw[0] >> 4)?;
        let version = raw[0] & 0x0F;
        if version != UTP_VERSION {
            return Err(ProtoError::Wire(format!("unsupported uTP version {version}")));
        }
        Ok(Self {
            pkt_type,
            version,
            extension: raw[1],
            connection_id: u16::from_be_bytes([raw[2], raw[3]]),
            timestamp_micros: u32::from_be_bytes([raw[4], raw[5], raw[6], raw[7]]),
            timestamp_diff_micros: u32::from_be_bytes([raw[8], raw[9], raw[10], raw[11]]),
            wnd_size: u32::from_be_bytes([raw[12], raw[13], raw[14], raw[15]]),
            seq_nr: u16::from_be_bytes([raw[16], raw[17]]),
            ack_nr: u16::from_be_bytes([raw[18], raw[19]]),
        })
    }
}

/// Complete BEP 29 uTP packet with optional Selective ACK extension and payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UtpPacket {
    pub header: UtpHeader,
    pub sack: Option<Vec<u8>>,
    pub payload: Bytes,
}

impl UtpPacket {
    pub fn encode(&self) -> Bytes {
        let mut hdr = self.header;
        let sack_bytes = self.sack.as_deref().filter(|b| !b.is_empty());
        hdr.extension = if sack_bytes.is_some() {
            UTP_EXT_SACK
        } else {
            UTP_EXT_NONE
        };
        let ext_len = sack_bytes.map(|b| 2 + b.len()).unwrap_or(0);
        let mut out = BytesMut::with_capacity(UTP_HEADER_LEN + ext_len + self.payload.len());
        out.put_slice(&hdr.encode());
        if let Some(sb) = sack_bytes {
            out.put_u8(UTP_EXT_NONE);
            out.put_u8(sb.len().min(255) as u8);
            out.put_slice(&sb[..sb.len().min(255)]);
        }
        out.put_slice(&self.payload);
        out.freeze()
    }

    pub fn decode(raw: &[u8]) -> Result<Self, ProtoError> {
        let header = UtpHeader::decode(raw)?;
        let mut offset = UTP_HEADER_LEN;
        let mut ext = header.extension;
        let mut sack = None;
        let mut steps = 0usize;
        while ext != UTP_EXT_NONE {
            steps += 1;
            if steps > 16 || offset + 2 > raw.len() {
                return Err(ProtoError::Wire("malformed uTP extension chain".into()));
            }
            let next_ext = raw[offset];
            let ext_len = raw[offset + 1] as usize;
            offset += 2;
            if offset + ext_len > raw.len() {
                return Err(ProtoError::Wire("truncated uTP extension".into()));
            }
            if ext == UTP_EXT_SACK {
                sack = Some(raw[offset..offset + ext_len].to_vec());
            }
            offset += ext_len;
            ext = next_ext;
        }
        Ok(Self {
            header,
            sack,
            payload: Bytes::copy_from_slice(&raw[offset..]),
        })
    }
}

/// Sequence number comparison in 16-bit wrap-around space (`a < b`).
pub fn seq_less(a: u16, b: u16) -> bool {
    let diff = b.wrapping_sub(a);
    diff > 0 && diff < 32_768
}

/// Sequence number comparison in 16-bit wrap-around space (`a <= b`).
pub fn seq_lte(a: u16, b: u16) -> bool {
    a == b || seq_less(a, b)
}

/// Build BEP 29 SACK bitmask covering packets at `ack_nr + 2 + bit_index`.
pub fn build_sack_bitmask(ack_nr: u16, out_of_order: impl Iterator<Item = u16>) -> Option<Vec<u8>> {
    let mut offsets = Vec::new();
    for seq in out_of_order {
        let diff = seq.wrapping_sub(ack_nr);
        if (2..=257).contains(&diff) {
            offsets.push((diff - 2) as usize);
        }
    }
    if offsets.is_empty() {
        return None;
    }
    let max_bit = *offsets.iter().max().unwrap();
    let byte_len = ((max_bit / 8) + 1).div_ceil(4) * 4;
    let mut mask = vec![0u8; byte_len.min(32)];
    for bit in offsets {
        let byte_idx = bit / 8;
        if byte_idx < mask.len() {
            mask[byte_idx] |= 1 << (bit % 8);
        }
    }
    Some(mask)
}

/// Decode BEP 29 SACK bitmask into acknowledged sequence numbers after `ack_nr`.
pub fn decode_sack_bitmask(ack_nr: u16, mask: &[u8]) -> Vec<u16> {
    let mut out = Vec::new();
    for (byte_idx, &byte_val) in mask.iter().enumerate() {
        if byte_val == 0 {
            continue;
        }
        for bit in 0..8 {
            if (byte_val & (1 << bit)) != 0 {
                let offset = (byte_idx * 8 + bit + 2) as u16;
                out.push(ack_nr.wrapping_add(offset));
            }
        }
    }
    out
}

/// BEP 29 LEDBAT congestion controller: saturates link bandwidth while yielding within
/// milliseconds whenever queuing delay exceeds 100 ms.
#[derive(Debug, Clone)]
pub struct LedbatController {
    base_delays: VecDeque<u32>,
    cwnd_bytes: f64,
    min_cwnd_bytes: f64,
    max_cwnd_bytes: f64,
}

impl Default for LedbatController {
    fn default() -> Self {
        Self::new()
    }
}

impl LedbatController {
    pub fn new() -> Self {
        Self {
            base_delays: VecDeque::with_capacity(16),
            cwnd_bytes: 32_768.0,
            min_cwnd_bytes: 4_096.0,
            max_cwnd_bytes: 4.0 * 1024.0 * 1024.0,
        }
    }

    pub fn cwnd(&self) -> u32 {
        self.cwnd_bytes.round() as u32
    }

    pub fn base_delay_us(&self) -> u32 {
        self.base_delays.iter().copied().min().unwrap_or(0)
    }

    pub fn on_ack(&mut self, bytes_acked: usize, one_way_delay_us: u32) {
        if self.base_delays.len() >= 16 {
            self.base_delays.pop_front();
        }
        self.base_delays.push_back(one_way_delay_us);

        let base = self.base_delay_us();
        let queuing_delay = one_way_delay_us.saturating_sub(base) as f64;
        let target = LEDBAT_TARGET_DELAY_US as f64;
        let off_target = (target - queuing_delay) / target;
        let clamped_off = off_target.clamp(-1.0, 1.0);

        let max_gain = (bytes_acked as f64) * 1.5;
        let delta = clamped_off * max_gain * ((bytes_acked as f64) / self.cwnd_bytes.max(1.0));
        self.cwnd_bytes = (self.cwnd_bytes + delta).clamp(self.min_cwnd_bytes, self.max_cwnd_bytes);
    }

    pub fn on_loss(&mut self) {
        self.cwnd_bytes = (self.cwnd_bytes * 0.5).max(self.min_cwnd_bytes);
    }
}

/// BEP 55 `ut_holepunch` extension message for NAT UDP hole punching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UtHolepunchMsg {
    Rendezvous(SocketAddr),
    Connect(SocketAddr),
    Error { addr: SocketAddr, error_code: u32 },
}

impl UtHolepunchMsg {
    pub fn encode(&self) -> Bytes {
        let (msg_type, addr, err_code) = match self {
            UtHolepunchMsg::Rendezvous(a) => (0u8, *a, 0u32),
            UtHolepunchMsg::Connect(a) => (1u8, *a, 0u32),
            UtHolepunchMsg::Error { addr, error_code } => (2u8, *addr, *error_code),
        };
        let mut buf = BytesMut::with_capacity(24);
        buf.put_u8(msg_type);
        match addr {
            SocketAddr::V4(v4) => {
                buf.put_u8(0);
                buf.put_slice(&v4.ip().octets());
                buf.put_u16(v4.port());
            }
            SocketAddr::V6(v6) => {
                buf.put_u8(1);
                buf.put_slice(&v6.ip().octets());
                buf.put_u16(v6.port());
            }
        }
        buf.put_u32(err_code);
        buf.freeze()
    }

    pub fn decode(raw: &[u8]) -> Result<Self, ProtoError> {
        if raw.len() < 12 {
            return Err(ProtoError::Wire("ut_holepunch message too short".into()));
        }
        let msg_type = raw[0];
        let addr_type = raw[1];
        let (addr, off) = match addr_type {
            0 => {
                if raw.len() < 12 {
                    return Err(ProtoError::Wire("ut_holepunch IPv4 too short".into()));
                }
                let ip = Ipv4Addr::new(raw[2], raw[3], raw[4], raw[5]);
                let port = u16::from_be_bytes([raw[6], raw[7]]);
                (SocketAddr::new(IpAddr::V4(ip), port), 8)
            }
            1 => {
                if raw.len() < 24 {
                    return Err(ProtoError::Wire("ut_holepunch IPv6 too short".into()));
                }
                let mut oct = [0u8; 16];
                oct.copy_from_slice(&raw[2..18]);
                let ip = Ipv6Addr::from(oct);
                let port = u16::from_be_bytes([raw[18], raw[19]]);
                (SocketAddr::new(IpAddr::V6(ip), port), 20)
            }
            _ => return Err(ProtoError::Wire("invalid ut_holepunch addr_type".into())),
        };
        let error_code = u32::from_be_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]]);
        match msg_type {
            0 => Ok(UtHolepunchMsg::Rendezvous(addr)),
            1 => Ok(UtHolepunchMsg::Connect(addr)),
            2 => Ok(UtHolepunchMsg::Error { addr, error_code }),
            other => Err(ProtoError::Wire(format!(
                "unknown ut_holepunch msg_type {other}"
            ))),
        }
    }
}
