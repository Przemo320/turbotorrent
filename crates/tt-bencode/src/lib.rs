use std::collections::BTreeMap;

use bytes::{BufMut, BytesMut};
use sha1::{Digest, Sha1};
use sha2::Sha256;
use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum BencodeError {
    #[error("unexpected end of bencode input")]
    UnexpectedEof,
    #[error("invalid bencode token '{0}' at offset {1}")]
    InvalidToken(char, usize),
    #[error("invalid integer encoding at offset {0}")]
    InvalidInteger(usize),
    #[error("invalid byte string length at offset {0}")]
    InvalidLength(usize),
    #[error("trailing bytes after root value at offset {0}")]
    TrailingBytes(usize),
    #[error("recursion depth limit exceeded at offset {0}")]
    MaxDepthExceeded(usize),
    #[error("missing or invalid 'info' dictionary")]
    MissingInfoDict,
}

const MAX_DEPTH: usize = 64;

/// Zero-copy Bencode value referencing slices of the original input buffer.
/// Every dictionary entry also retains the exact raw slice `&'a [u8]` of its value,
/// guaranteeing byte-identical `info_hash` computation even on non-canonical `.torrent` files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BVal<'a> {
    Int(i64),
    Bytes(&'a [u8]),
    List(Vec<BVal<'a>>),
    Dict(Vec<(&'a [u8], BVal<'a>, &'a [u8])>),
}

impl<'a> BVal<'a> {
    pub fn as_int(&self) -> Option<i64> {
        match self {
            BVal::Int(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        self.as_int().and_then(|v| u64::try_from(v).ok())
    }

    pub fn as_bytes(&self) -> Option<&'a [u8]> {
        match self {
            BVal::Bytes(b) => Some(b),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&'a str> {
        self.as_bytes().and_then(|b| std::str::from_utf8(b).ok())
    }

    pub fn as_list(&self) -> Option<&[BVal<'a>]> {
        match self {
            BVal::List(l) => Some(l),
            _ => None,
        }
    }

    pub fn dict_get(&self, key: &[u8]) -> Option<&BVal<'a>> {
        match self {
            BVal::Dict(entries) => entries
                .iter()
                .find(|(k, _, _)| *k == key)
                .map(|(_, v, _)| v),
            _ => None,
        }
    }

    pub fn dict_get_raw(&self, key: &[u8]) -> Option<&'a [u8]> {
        match self {
            BVal::Dict(entries) => entries
                .iter()
                .find(|(k, _, _)| *k == key)
                .map(|(_, _, raw)| *raw),
            _ => None,
        }
    }

    pub fn to_owned_val(&self) -> BOwned {
        match self {
            BVal::Int(v) => BOwned::Int(*v),
            BVal::Bytes(b) => BOwned::Bytes(b.to_vec()),
            BVal::List(items) => BOwned::List(items.iter().map(BVal::to_owned_val).collect()),
            BVal::Dict(entries) => {
                let mut map = BTreeMap::new();
                for (k, v, _) in entries {
                    map.insert(k.to_vec(), v.to_owned_val());
                }
                BOwned::Dict(map)
            }
        }
    }
}

/// Owned Bencode value for canonical BEP 3 serialization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BOwned {
    Int(i64),
    Bytes(Vec<u8>),
    List(Vec<BOwned>),
    Dict(BTreeMap<Vec<u8>, BOwned>),
}

impl BOwned {
    pub fn dict() -> Self {
        BOwned::Dict(BTreeMap::new())
    }

    pub fn insert(&mut self, key: impl Into<Vec<u8>>, val: BOwned) {
        if let BOwned::Dict(map) = self {
            map.insert(key.into(), val);
        }
    }

    pub fn str(s: impl AsRef<[u8]>) -> Self {
        BOwned::Bytes(s.as_ref().to_vec())
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut buf = BytesMut::with_capacity(128);
        self.encode_into(&mut buf);
        buf.to_vec()
    }

    pub fn encode_into(&self, buf: &mut BytesMut) {
        match self {
            BOwned::Int(v) => {
                buf.put_u8(b'i');
                buf.put_slice(v.to_string().as_bytes());
                buf.put_u8(b'e');
            }
            BOwned::Bytes(b) => {
                buf.put_slice(b.len().to_string().as_bytes());
                buf.put_u8(b':');
                buf.put_slice(b);
            }
            BOwned::List(items) => {
                buf.put_u8(b'l');
                for item in items {
                    item.encode_into(buf);
                }
                buf.put_u8(b'e');
            }
            BOwned::Dict(map) => {
                buf.put_u8(b'd');
                for (k, v) in map {
                    buf.put_slice(k.len().to_string().as_bytes());
                    buf.put_u8(b':');
                    buf.put_slice(k);
                    v.encode_into(buf);
                }
                buf.put_u8(b'e');
            }
        }
    }
}

/// Parse an entire buffer as a single Bencode value. Fails if trailing bytes remain.
pub fn parse(input: &[u8]) -> Result<BVal<'_>, BencodeError> {
    let (val, consumed) = parse_prefix(input)?;
    if consumed != input.len() {
        return Err(BencodeError::TrailingBytes(consumed));
    }
    Ok(val)
}

/// Parse a Bencode value from the start of `input`, returning `(value, bytes_consumed)`.
/// Useful for protocols like BEP 9 (`ut_metadata`) where raw binary data follows a Bencode header.
pub fn parse_prefix(input: &[u8]) -> Result<(BVal<'_>, usize), BencodeError> {
    let mut offset = 0;
    let val = parse_at(input, &mut offset, 0)?;
    Ok((val, offset))
}

/// Extract the exact raw bytes of the root `info` dictionary for SHA-1 `info_hash` calculation.
pub fn extract_info_raw_bytes(torrent_bytes: &[u8]) -> Result<&[u8], BencodeError> {
    let root = parse(torrent_bytes)?;
    let raw = root
        .dict_get_raw(b"info")
        .ok_or(BencodeError::MissingInfoDict)?;
    if raw.first() != Some(&b'd') {
        return Err(BencodeError::MissingInfoDict);
    }
    Ok(raw)
}

/// Compute the 20-byte SHA-1 `info_hash` directly from raw `.torrent` bytes.
pub fn compute_info_hash(torrent_bytes: &[u8]) -> Result<[u8; 20], BencodeError> {
    let raw_info = extract_info_raw_bytes(torrent_bytes)?;
    Ok(sha1_bytes(raw_info))
}

/// Compute SHA-1 over any byte slice (e.g. raw `info` dictionary from `ut_metadata`).
pub fn sha1_bytes(data: &[u8]) -> [u8; 20] {
    let mut hasher = Sha1::new();
    hasher.update(data);
    hasher.finalize().into()
}

/// Compute SHA-256 over any byte slice (e.g. BEP 52 BitTorrent v2 Merkle trees & infohash).
pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize().into()
}

fn parse_at<'a>(
    input: &'a [u8],
    offset: &mut usize,
    depth: usize,
) -> Result<BVal<'a>, BencodeError> {
    if depth > MAX_DEPTH {
        return Err(BencodeError::MaxDepthExceeded(*offset));
    }
    let first = *input.get(*offset).ok_or(BencodeError::UnexpectedEof)?;
    match first {
        b'i' => parse_int(input, offset),
        b'l' => parse_list(input, offset, depth + 1),
        b'd' => parse_dict(input, offset, depth + 1),
        b'0'..=b'9' => parse_bytes(input, offset).map(BVal::Bytes),
        other => Err(BencodeError::InvalidToken(other as char, *offset)),
    }
}

fn parse_int<'a>(input: &'a [u8], offset: &mut usize) -> Result<BVal<'a>, BencodeError> {
    let start = *offset;
    *offset += 1; // skip 'i'
    let end_rel = input
        .get(*offset..)
        .ok_or(BencodeError::UnexpectedEof)?
        .iter()
        .position(|&b| b == b'e')
        .ok_or(BencodeError::UnexpectedEof)?;
    let num_bytes = &input[*offset..*offset + end_rel];
    if num_bytes.is_empty() {
        return Err(BencodeError::InvalidInteger(start));
    }
    // Reject '-0' and leading zeros like '01' or '-01' per BEP 3
    if (num_bytes.len() > 1 && num_bytes[0] == b'0')
        || (num_bytes[0] == b'-' && (num_bytes.len() == 1 || num_bytes[1] == b'0'))
    {
        return Err(BencodeError::InvalidInteger(start));
    }
    let num_str = std::str::from_utf8(num_bytes).map_err(|_| BencodeError::InvalidInteger(start))?;
    let val = num_str
        .parse::<i64>()
        .map_err(|_| BencodeError::InvalidInteger(start))?;
    *offset += end_rel + 1; // skip digits + 'e'
    Ok(BVal::Int(val))
}

fn parse_bytes<'a>(input: &'a [u8], offset: &mut usize) -> Result<&'a [u8], BencodeError> {
    let start = *offset;
    let colon_rel = input
        .get(*offset..)
        .ok_or(BencodeError::UnexpectedEof)?
        .iter()
        .position(|&b| b == b':')
        .ok_or(BencodeError::UnexpectedEof)?;
    let len_bytes = &input[*offset..*offset + colon_rel];
    if len_bytes.is_empty() || (len_bytes.len() > 1 && len_bytes[0] == b'0') {
        return Err(BencodeError::InvalidLength(start));
    }
    let len_str = std::str::from_utf8(len_bytes).map_err(|_| BencodeError::InvalidLength(start))?;
    let len = len_str
        .parse::<usize>()
        .map_err(|_| BencodeError::InvalidLength(start))?;
    let data_start = *offset + colon_rel + 1;
    let data_end = data_start
        .checked_add(len)
        .ok_or(BencodeError::InvalidLength(start))?;
    if data_end > input.len() {
        return Err(BencodeError::UnexpectedEof);
    }
    *offset = data_end;
    Ok(&input[data_start..data_end])
}

fn parse_list<'a>(
    input: &'a [u8],
    offset: &mut usize,
    depth: usize,
) -> Result<BVal<'a>, BencodeError> {
    *offset += 1; // skip 'l'
    let mut items = Vec::new();
    loop {
        let next = *input.get(*offset).ok_or(BencodeError::UnexpectedEof)?;
        if next == b'e' {
            *offset += 1;
            break;
        }
        items.push(parse_at(input, offset, depth)?);
    }
    Ok(BVal::List(items))
}

fn parse_dict<'a>(
    input: &'a [u8],
    offset: &mut usize,
    depth: usize,
) -> Result<BVal<'a>, BencodeError> {
    *offset += 1; // skip 'd'
    let mut entries = Vec::new();
    loop {
        let next = *input.get(*offset).ok_or(BencodeError::UnexpectedEof)?;
        if next == b'e' {
            *offset += 1;
            break;
        }
        let key = parse_bytes(input, offset)?;
        let val_start = *offset;
        let val = parse_at(input, offset, depth)?;
        let val_raw = &input[val_start..*offset];
        entries.push((key, val, val_raw));
    }
    Ok(BVal::Dict(entries))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_primitives_and_validation() {
        assert_eq!(parse(b"i0e").unwrap(), BVal::Int(0));
        assert_eq!(parse(b"i42e").unwrap(), BVal::Int(42));
        assert_eq!(parse(b"i-999e").unwrap(), BVal::Int(-999));
        assert!(parse(b"i-0e").is_err());
        assert!(parse(b"i03e").is_err());
        assert_eq!(parse(b"0:").unwrap(), BVal::Bytes(b""));
        assert_eq!(parse(b"4:spam").unwrap(), BVal::Bytes(b"spam"));
        assert!(parse(b"5:spam").is_err());
    }

    #[test]
    fn test_parse_prefix_for_ut_metadata() {
        let mut payload = BOwned::dict();
        payload.insert("msg_type", BOwned::Int(1));
        payload.insert("piece", BOwned::Int(0));
        payload.insert("total_size", BOwned::Int(5));
        let mut wire = payload.encode();
        wire.extend_from_slice(b"hello");

        let (header, consumed) = parse_prefix(&wire).unwrap();
        assert_eq!(header.dict_get(b"msg_type").unwrap().as_int(), Some(1));
        assert_eq!(&wire[consumed..], b"hello");
    }

    #[test]
    fn test_preserves_noncanonical_raw_info_for_hash() {
        // Deliberately non-sorted keys inside `info` ("z" before "a"):
        // a re-serializing parser would alter the bytes and break info_hash!
        let raw_info = b"d1:zi1e1:a4:test4:name4:demo12:piece lengthi16384e6:pieces20:01234567890123456789e";
        let mut torrent = b"d8:announce18:http://tracker/ann4:info".to_vec();
        torrent.extend_from_slice(raw_info);
        torrent.push(b'e');

        let extracted = extract_info_raw_bytes(&torrent).unwrap();
        assert_eq!(extracted, raw_info);
        assert_eq!(compute_info_hash(&torrent).unwrap(), sha1_bytes(raw_info));
    }

    #[test]
    fn test_roundtrip_canonical_encoding() {
        let mut root = BOwned::dict();
        root.insert("z_last", BOwned::Int(10));
        root.insert(
            "a_first",
            BOwned::List(vec![BOwned::str(" turbo "), BOwned::Int(-5)]),
        );
        let encoded = root.encode();
        assert_eq!(encoded, b"d7:a_firstl7: turbo i-5ee6:z_lasti10ee");
        let parsed = parse(&encoded).unwrap();
        assert_eq!(parsed.to_owned_val(), root);
    }
}
