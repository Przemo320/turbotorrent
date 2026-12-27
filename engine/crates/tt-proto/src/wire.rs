use std::net::SocketAddr;

use bytes::{Buf, BufMut, Bytes, BytesMut};
use tokio_util::codec::{Decoder, Encoder};
use tt_bencode::{parse, parse_prefix, BOwned, BVal};

use crate::metainfo::{
    encode_compact_ipv4, parse_compact_ipv4, parse_compact_ipv6, ProtoError,
};

pub const PSTR: &[u8; 19] = b"BitTorrent protocol";
pub const HANDSHAKE_LEN: usize = 68;
pub const MAX_FRAME_LEN: usize = 2 * 1024 * 1024; // 2 MiB max frame guard

// Local extension IDs advertised in our BEP 10 extended handshake
pub const LOCAL_EXT_UT_METADATA: u8 = 1;
pub const LOCAL_EXT_UT_PEX: u8 = 2;
pub const LOCAL_EXT_UT_HOLEPUNCH: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Handshake {
    pub reserved: [u8; 8],
    pub info_hash: [u8; 20],
    pub peer_id: [u8; 20],
}

impl Handshake {
    pub fn new(info_hash: [u8; 20], peer_id: [u8; 20]) -> Self {
        let mut reserved = [0u8; 8];
        reserved[5] |= 0x10; // BEP 10 Extension Protocol
        reserved[7] |= 0x04; // BEP 6 Fast Extension
        reserved[7] |= 0x01; // BEP 5 DHT
        Self {
            reserved,
            info_hash,
            peer_id,
        }
    }

    pub fn supports_extensions(&self) -> bool {
        (self.reserved[5] & 0x10) != 0
    }

    pub fn supports_fast(&self) -> bool {
        (self.reserved[7] & 0x04) != 0
    }

    pub fn supports_dht(&self) -> bool {
        (self.reserved[7] & 0x01) != 0
    }

    pub fn to_bytes(&self) -> [u8; HANDSHAKE_LEN] {
        let mut buf = [0u8; HANDSHAKE_LEN];
        buf[0] = 19;
        buf[1..20].copy_from_slice(PSTR);
        buf[20..28].copy_from_slice(&self.reserved);
        buf[28..48].copy_from_slice(&self.info_hash);
        buf[48..68].copy_from_slice(&self.peer_id);
        buf
    }

    pub fn from_bytes(buf: &[u8; HANDSHAKE_LEN]) -> Result<Self, ProtoError> {
        if buf[0] != 19 || &buf[1..20] != PSTR {
            return Err(ProtoError::Wire("invalid BitTorrent handshake magic".into()));
        }
        let mut reserved = [0u8; 8];
        let mut info_hash = [0u8; 20];
        let mut peer_id = [0u8; 20];
        reserved.copy_from_slice(&buf[20..28]);
        info_hash.copy_from_slice(&buf[28..48]);
        peer_id.copy_from_slice(&buf[48..68]);
        Ok(Self {
            reserved,
            info_hash,
            peer_id,
        })
    }
}

/// Complete Peer Wire message set: BEP 3 + BEP 5 + BEP 6 (Fast) + BEP 10 (Extensions).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeerMessage {
    KeepAlive,
    Choke,
    Unchoke,
    Interested,
    NotInterested,
    Have(u32),
    Bitfield(Bytes),
    Request {
        index: u32,
        begin: u32,
        length: u32,
    },
    Piece {
        index: u32,
        begin: u32,
        block: Bytes,
    },
    Cancel {
        index: u32,
        begin: u32,
        length: u32,
    },
    Port(u16),
    // BEP 6 Fast Extension
    SuggestPiece(u32),
    HaveAll,
    HaveNone,
    RejectRequest {
        index: u32,
        begin: u32,
        length: u32,
    },
    AllowedFast(u32),
    // BEP 10 Extension Protocol
    Extended {
        ext_id: u8,
        payload: Bytes,
    },
    Unknown {
        id: u8,
        payload: Bytes,
    },
}

/// Zero-copy `tokio-util` codec for framing BitTorrent Peer Wire messages.
#[derive(Debug, Default, Clone, Copy)]
pub struct PeerCodec;

impl Decoder for PeerCodec {
    type Item = PeerMessage;
    type Error = ProtoError;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        if src.len() < 4 {
            return Ok(None);
        }
        let mut len_bytes = [0u8; 4];
        len_bytes.copy_from_slice(&src[0..4]);
        let frame_len = u32::from_be_bytes(len_bytes) as usize;

        if frame_len == 0 {
            src.advance(4);
            return Ok(Some(PeerMessage::KeepAlive));
        }
        if frame_len > MAX_FRAME_LEN {
            return Err(ProtoError::Wire(format!(
                "peer wire frame exceeds maximum allowed size: {frame_len}"
            )));
        }
        if src.len() < 4 + frame_len {
            src.reserve(4 + frame_len - src.len());
            return Ok(None);
        }

        src.advance(4);
        let mut frame = src.split_to(frame_len);
        let msg_id = frame.get_u8();

        let msg = match msg_id {
            0 => PeerMessage::Choke,
            1 => PeerMessage::Unchoke,
            2 => PeerMessage::Interested,
            3 => PeerMessage::NotInterested,
            4 => {
                ensure_len(&frame, 4, "Have")?;
                PeerMessage::Have(frame.get_u32())
            }
            5 => PeerMessage::Bitfield(frame.freeze()),
            6 => {
                ensure_len(&frame, 12, "Request")?;
                PeerMessage::Request {
                    index: frame.get_u32(),
                    begin: frame.get_u32(),
                    length: frame.get_u32(),
                }
            }
            7 => {
                if frame.len() < 8 {
                    return Err(ProtoError::Wire("Piece message shorter than 8 bytes".into()));
                }
                let index = frame.get_u32();
                let begin = frame.get_u32();
                let block = frame.freeze();
                PeerMessage::Piece {
                    index,
                    begin,
                    block,
                }
            }
            8 => {
                ensure_len(&frame, 12, "Cancel")?;
                PeerMessage::Cancel {
                    index: frame.get_u32(),
                    begin: frame.get_u32(),
                    length: frame.get_u32(),
                }
            }
            9 => {
                ensure_len(&frame, 2, "Port")?;
                PeerMessage::Port(frame.get_u16())
            }
            13 => {
                ensure_len(&frame, 4, "SuggestPiece")?;
                PeerMessage::SuggestPiece(frame.get_u32())
            }
            14 => PeerMessage::HaveAll,
            15 => PeerMessage::HaveNone,
            16 => {
                ensure_len(&frame, 12, "RejectRequest")?;
                PeerMessage::RejectRequest {
                    index: frame.get_u32(),
                    begin: frame.get_u32(),
                    length: frame.get_u32(),
                }
            }
            17 => {
                ensure_len(&frame, 4, "AllowedFast")?;
                PeerMessage::AllowedFast(frame.get_u32())
            }
            20 => {
                if frame.is_empty() {
                    return Err(ProtoError::Wire("empty Extended message".into()));
                }
                let ext_id = frame.get_u8();
                PeerMessage::Extended {
                    ext_id,
                    payload: frame.freeze(),
                }
            }
            other => PeerMessage::Unknown {
                id: other,
                payload: frame.freeze(),
            },
        };

        Ok(Some(msg))
    }
}

impl Encoder<PeerMessage> for PeerCodec {
    type Error = ProtoError;

    fn encode(&mut self, item: PeerMessage, dst: &mut BytesMut) -> Result<(), Self::Error> {
        match item {
            PeerMessage::KeepAlive => {
                dst.put_u32(0);
            }
            PeerMessage::Choke => {
                dst.put_u32(1);
                dst.put_u8(0);
            }
            PeerMessage::Unchoke => {
                dst.put_u32(1);
                dst.put_u8(1);
            }
            PeerMessage::Interested => {
                dst.put_u32(1);
                dst.put_u8(2);
            }
            PeerMessage::NotInterested => {
                dst.put_u32(1);
                dst.put_u8(3);
            }
            PeerMessage::Have(idx) => {
                dst.put_u32(5);
                dst.put_u8(4);
                dst.put_u32(idx);
            }
            PeerMessage::Bitfield(bf) => {
                dst.put_u32(1 + bf.len() as u32);
                dst.put_u8(5);
                dst.extend_from_slice(&bf);
            }
            PeerMessage::Request {
                index,
                begin,
                length,
            } => {
                dst.put_u32(13);
                dst.put_name_triple(6, index, begin, length);
            }
            PeerMessage::Piece {
                index,
                begin,
                block,
            } => {
                dst.put_u32(9 + block.len() as u32);
                dst.put_u8(7);
                dst.put_u32(index);
                dst.put_u32(begin);
                dst.extend_from_slice(&block);
            }
            PeerMessage::Cancel {
                index,
                begin,
                length,
            } => {
                dst.put_u32(13);
                dst.put_name_triple(8, index, begin, length);
            }
            PeerMessage::Port(port) => {
                dst.put_u32(3);
                dst.put_u8(9);
                dst.put_u16(port);
            }
            PeerMessage::SuggestPiece(idx) => {
                dst.put_u32(5);
                dst.put_u8(13);
                dst.put_u32(idx);
            }
            PeerMessage::HaveAll => {
                dst.put_u32(1);
                dst.put_u8(14);
            }
            PeerMessage::HaveNone => {
                dst.put_u32(1);
                dst.put_u8(15);
            }
            PeerMessage::RejectRequest {
                index,
                begin,
                length,
            } => {
                dst.put_u32(13);
                dst.put_name_triple(16, index, begin, length);
            }
            PeerMessage::AllowedFast(idx) => {
                dst.put_u32(5);
                dst.put_u8(17);
                dst.put_u32(idx);
            }
            PeerMessage::Extended { ext_id, payload } => {
                dst.put_u32(2 + payload.len() as u32);
                dst.put_u8(20);
                dst.put_u8(ext_id);
                dst.extend_from_slice(&payload);
            }
            PeerMessage::Unknown { id, payload } => {
                dst.put_u32(1 + payload.len() as u32);
                dst.put_u8(id);
                dst.extend_from_slice(&payload);
            }
        }
        Ok(())
    }
}

trait BufTripleExt {
    fn put_name_triple(&mut self, id: u8, a: u32, b: u32, c: u32);
}

impl BufTripleExt for BytesMut {
    fn put_name_triple(&mut self, id: u8, a: u32, b: u32, c: u32) {
        self.put_u8(id);
        self.put_u32(a);
        self.put_u32(b);
        self.put_u32(c);
    }
}

fn ensure_len(buf: &BytesMut, expected: usize, name: &str) -> Result<(), ProtoError> {
    if buf.len() != expected {
        return Err(ProtoError::Wire(format!(
            "invalid {name} payload length: expected {expected}, got {}",
            buf.len()
        )));
    }
    Ok(())
}

/// BEP 10 Extended Handshake (`ext_id = 0`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtendedHandshake {
    pub ut_metadata_id: Option<u8>,
    pub ut_pex_id: Option<u8>,
    pub ut_holepunch_id: Option<u8>,
    pub client_version: Option<String>,
    pub metadata_size: Option<usize>,
    pub reqq: Option<usize>,
    pub listen_port: Option<u16>,
}

impl ExtendedHandshake {
    pub fn local_default(metadata_size: Option<usize>, listen_port: u16) -> Self {
        Self {
            ut_metadata_id: Some(LOCAL_EXT_UT_METADATA),
            ut_pex_id: Some(LOCAL_EXT_UT_PEX),
            ut_holepunch_id: Some(LOCAL_EXT_UT_HOLEPUNCH),
            client_version: Some("TurboTorrent 1.1".to_string()),
            metadata_size,
            reqq: Some(500),
            listen_port: Some(listen_port),
        }
    }

    pub fn encode(&self) -> Bytes {
        let mut m = BOwned::dict();
        if let Some(id) = self.ut_metadata_id {
            m.insert("ut_metadata", BOwned::Int(id as i64));
        }
        if let Some(id) = self.ut_pex_id {
            m.insert("ut_pex", BOwned::Int(id as i64));
        }
        if let Some(id) = self.ut_holepunch_id {
            m.insert("ut_holepunch", BOwned::Int(id as i64));
        }

        let mut root = BOwned::dict();
        root.insert("m", m);
        if let Some(ref v) = self.client_version {
            root.insert("v", BOwned::str(v));
        }
        if let Some(ms) = self.metadata_size {
            root.insert("metadata_size", BOwned::Int(ms as i64));
        }
        if let Some(rq) = self.reqq {
            root.insert("reqq", BOwned::Int(rq as i64));
        }
        if let Some(p) = self.listen_port {
            root.insert("p", BOwned::Int(p as i64));
        }
        Bytes::from(root.encode())
    }

    pub fn decode(payload: &[u8]) -> Result<Self, ProtoError> {
        let val = parse(payload)?;
        let mut hs = ExtendedHandshake::default();
        if let Some(m) = val.dict_get(b"m") {
            hs.ut_metadata_id = m
                .dict_get(b"ut_metadata")
                .and_then(BVal::as_int)
                .and_then(|v| u8::try_from(v).ok())
                .filter(|&v| v > 0);
            hs.ut_pex_id = m
                .dict_get(b"ut_pex")
                .and_then(BVal::as_int)
                .and_then(|v| u8::try_from(v).ok())
                .filter(|&v| v > 0);
            hs.ut_holepunch_id = m
                .dict_get(b"ut_holepunch")
                .and_then(BVal::as_int)
                .and_then(|v| u8::try_from(v).ok())
                .filter(|&v| v > 0);
        }
        hs.client_version = val
            .dict_get(b"v")
            .and_then(BVal::as_bytes)
            .map(|b| String::from_utf8_lossy(b).into_owned());
        hs.metadata_size = val
            .dict_get(b"metadata_size")
            .and_then(BVal::as_u64)
            .map(|v| v as usize);
        hs.reqq = val
            .dict_get(b"reqq")
            .and_then(BVal::as_u64)
            .map(|v| v as usize);
        hs.listen_port = val
            .dict_get(b"p")
            .and_then(BVal::as_u64)
            .and_then(|v| u16::try_from(v).ok());
        Ok(hs)
    }
}

/// BEP 9 `ut_metadata` extension message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UtMetadataMsg {
    Request {
        piece: u32,
    },
    Data {
        piece: u32,
        total_size: usize,
        block: Bytes,
    },
    Reject {
        piece: u32,
    },
}

impl UtMetadataMsg {
    pub fn encode(&self) -> Bytes {
        let mut d = BOwned::dict();
        match self {
            UtMetadataMsg::Request { piece } => {
                d.insert("msg_type", BOwned::Int(0));
                d.insert("piece", BOwned::Int(*piece as i64));
                Bytes::from(d.encode())
            }
            UtMetadataMsg::Data {
                piece,
                total_size,
                block,
            } => {
                d.insert("msg_type", BOwned::Int(1));
                d.insert("piece", BOwned::Int(*piece as i64));
                d.insert("total_size", BOwned::Int(*total_size as i64));
                let mut out = d.encode();
                out.extend_from_slice(block);
                Bytes::from(out)
            }
            UtMetadataMsg::Reject { piece } => {
                d.insert("msg_type", BOwned::Int(2));
                d.insert("piece", BOwned::Int(*piece as i64));
                Bytes::from(d.encode())
            }
        }
    }

    pub fn decode(payload: &Bytes) -> Result<Self, ProtoError> {
        let (hdr, consumed) = parse_prefix(payload)?;
        let msg_type = hdr
            .dict_get(b"msg_type")
            .and_then(BVal::as_int)
            .ok_or(ProtoError::Wire("missing ut_metadata msg_type".into()))?;
        let piece = hdr
            .dict_get(b"piece")
            .and_then(BVal::as_u64)
            .ok_or(ProtoError::Wire("missing ut_metadata piece".into()))? as u32;

        match msg_type {
            0 => Ok(UtMetadataMsg::Request { piece }),
            1 => {
                let total_size = hdr
                    .dict_get(b"total_size")
                    .and_then(BVal::as_u64)
                    .unwrap_or((payload.len() - consumed) as u64)
                    as usize;
                let block = payload.slice(consumed..);
                Ok(UtMetadataMsg::Data {
                    piece,
                    total_size,
                    block,
                })
            }
            2 => Ok(UtMetadataMsg::Reject { piece }),
            other => Err(ProtoError::Wire(format!(
                "unknown ut_metadata msg_type {other}"
            ))),
        }
    }
}

/// BEP 11 Peer Exchange (`ut_pex`) payload.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UtPexMsg {
    pub added: Vec<SocketAddr>,
    pub dropped: Vec<SocketAddr>,
}

impl UtPexMsg {
    pub fn encode(&self) -> Bytes {
        let added_v4 = encode_compact_ipv4(&self.added);
        let flags = vec![0u8; added_v4.len() / 6];
        let dropped_v4 = encode_compact_ipv4(&self.dropped);

        let mut d = BOwned::dict();
        d.insert("added", BOwned::Bytes(added_v4));
        d.insert("added.f", BOwned::Bytes(flags));
        d.insert("dropped", BOwned::Bytes(dropped_v4));
        Bytes::from(d.encode())
    }

    pub fn decode(payload: &[u8]) -> Result<Self, ProtoError> {
        let val = parse(payload)?;
        let mut added = Vec::new();
        let mut dropped = Vec::new();

        if let Some(raw) = val.dict_get(b"added").and_then(BVal::as_bytes) {
            added.extend(parse_compact_ipv4(raw));
        }
        if let Some(raw6) = val.dict_get(b"added6").and_then(BVal::as_bytes) {
            added.extend(parse_compact_ipv6(raw6));
        }
        if let Some(raw) = val.dict_get(b"dropped").and_then(BVal::as_bytes) {
            dropped.extend(parse_compact_ipv4(raw));
        }
        if let Some(raw6) = val.dict_get(b"dropped6").and_then(BVal::as_bytes) {
            dropped.extend(parse_compact_ipv6(raw6));
        }

        Ok(Self { added, dropped })
    }
}

/// Compact piece bitfield helper following BEP 3 MSB-first bit ordering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitField {
    bytes: Vec<u8>,
    num_pieces: usize,
    ones: usize,
}

impl BitField {
    pub fn new_empty(num_pieces: usize) -> Self {
        Self {
            bytes: vec![0u8; num_pieces.div_ceil(8)],
            num_pieces,
            ones: 0,
        }
    }

    pub fn new_full(num_pieces: usize) -> Self {
        let mut bf = Self::new_empty(num_pieces);
        for i in 0..num_pieces {
            bf.set(i, true);
        }
        bf
    }

    pub fn from_wire(raw: &[u8], num_pieces: usize) -> Self {
        let expected = num_pieces.div_ceil(8);
        let mut bytes = vec![0u8; expected];
        let copy_len = raw.len().min(expected);
        bytes[..copy_len].copy_from_slice(&raw[..copy_len]);
        // Mask trailing spare bits
        let mut ones = 0;
        for idx in 0..num_pieces {
            if (bytes[idx / 8] & (0x80 >> (idx % 8))) != 0 {
                ones += 1;
            }
        }
        if !num_pieces.is_multiple_of(8) && !bytes.is_empty() {
            let valid_bits = num_pieces % 8;
            let mask = 0xFFu8 << (8 - valid_bits);
            if let Some(last) = bytes.last_mut() {
                *last &= mask;
            }
        }
        Self {
            bytes,
            num_pieces,
            ones,
        }
    }

    pub fn has(&self, index: usize) -> bool {
        if index >= self.num_pieces {
            return false;
        }
        (self.bytes[index / 8] & (0x80 >> (index % 8))) != 0
    }

    pub fn set(&mut self, index: usize, val: bool) -> bool {
        if index >= self.num_pieces {
            return false;
        }
        let mask = 0x80 >> (index % 8);
        let byte = &mut self.bytes[index / 8];
        let prev = (*byte & mask) != 0;
        if prev == val {
            return false;
        }
        if val {
            *byte |= mask;
            self.ones += 1;
        } else {
            *byte &= !mask;
            self.ones -= 1;
        }
        true
    }

    pub fn count_ones(&self) -> usize {
        self.ones
    }

    pub fn len(&self) -> usize {
        self.num_pieces
    }

    pub fn is_empty(&self) -> bool {
        self.num_pieces == 0
    }

    pub fn is_complete(&self) -> bool {
        self.ones == self.num_pieces && self.num_pieces > 0
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}
