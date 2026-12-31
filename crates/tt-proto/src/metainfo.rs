use std::collections::HashMap;
use std::io::Read;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::path::{Path, PathBuf};

use bytes::Bytes;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use tt_bencode::{
    extract_info_raw_bytes, parse, sha1_bytes, sha256_bytes, BOwned, BVal, BencodeError,
};
use url::Url;

pub const BLOCK_SIZE: u32 = 16 * 1024; // 16 KiB standard BitTorrent block
pub const METADATA_PIECE_SIZE: usize = 16 * 1024; // 16 KiB BEP 9 metadata piece

#[derive(Debug, Error)]
pub enum ProtoError {
    #[error("bencode error: {0}")]
    Bencode(#[from] BencodeError),
    #[error("missing required torrent field: {0}")]
    MissingField(&'static str),
    #[error("invalid torrent metadata: {0}")]
    InvalidMeta(String),
    #[error("invalid magnet URI: {0}")]
    InvalidMagnet(String),
    #[error("invalid peer wire frame: {0}")]
    Wire(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TorrentFileEntry {
    pub path: PathBuf,
    pub display_path: String,
    pub length: u64,
    pub offset: u64,
    #[serde(skip)]
    pub pieces_root: Option<[u8; 32]>,
}

#[derive(Debug, Clone)]
pub struct TorrentMeta {
    pub info_hash: [u8; 20],
    pub info_hash_v2: Option<[u8; 32]>,
    pub meta_version: u8,
    pub raw_info: Bytes,
    pub name: String,
    pub piece_length: u32,
    pub pieces: Vec<[u8; 20]>,
    pub piece_layers: HashMap<[u8; 32], Vec<[u8; 32]>>,
    pub files: Vec<TorrentFileEntry>,
    pub total_length: u64,
    pub trackers: Vec<String>,
    pub web_seeds: Vec<String>,
    pub is_private: bool,
    pub is_multi_file: bool,
}

impl TorrentMeta {
    pub fn from_torrent_bytes(data: &[u8]) -> Result<Self, ProtoError> {
        let root = parse(data)?;
        let raw_info_slice = extract_info_raw_bytes(data)?;
        let raw_info = Bytes::copy_from_slice(raw_info_slice);

        let mut trackers = Vec::new();
        if let Some(ann) = root.dict_get(b"announce").and_then(BVal::as_str) {
            let trimmed = ann.trim();
            if !trimmed.is_empty() {
                trackers.push(trimmed.to_string());
            }
        }
        if let Some(tiers) = root.dict_get(b"announce-list").and_then(BVal::as_list) {
            for tier in tiers {
                if let Some(urls) = tier.as_list() {
                    for u in urls {
                        if let Some(s) = u.as_str() {
                            let s = s.trim().to_string();
                            if !s.is_empty() && !trackers.contains(&s) {
                                trackers.push(s);
                            }
                        }
                    }
                }
            }
        }

        let mut web_seeds = Vec::new();
        for key in [b"url-list".as_slice(), b"httpseeds".as_slice()] {
            if let Some(ws_val) = root.dict_get(key) {
                if let Some(single) = ws_val.as_str() {
                    let s = single.trim().to_string();
                    if !s.is_empty() && !web_seeds.contains(&s) {
                        web_seeds.push(s);
                    }
                } else if let Some(list) = ws_val.as_list() {
                    for item in list {
                        if let Some(s) = item.as_str() {
                            let s = s.trim().to_string();
                            if !s.is_empty() && !web_seeds.contains(&s) {
                                web_seeds.push(s);
                            }
                        }
                    }
                }
            }
        }

        let mut piece_layers = HashMap::new();
        if let Some(BVal::Dict(entries)) = root.dict_get(b"piece layers") {
            for (root_key, layer_val, _) in entries {
                if root_key.len() == 32 {
                    if let Some(layer_bytes) = layer_val.as_bytes() {
                        if layer_bytes.len().is_multiple_of(32) {
                            let mut rk = [0u8; 32];
                            rk.copy_from_slice(root_key);
                            let hashes = layer_bytes.as_chunks::<32>().0.to_vec();
                            piece_layers.insert(rk, hashes);
                        }
                    }
                }
            }
        }

        let info_val = root
            .dict_get(b"info")
            .ok_or(ProtoError::MissingField("info"))?;
        Self::parse_info_dict(info_val, raw_info, trackers, web_seeds, piece_layers)
    }

    pub fn from_info_bytes(
        raw_info_bytes: &[u8],
        expected_hash: Option<[u8; 20]>,
        trackers: Vec<String>,
        web_seeds: Vec<String>,
    ) -> Result<Self, ProtoError> {
        let info_val = parse(raw_info_bytes)?;
        let meta = Self::parse_info_dict(
            &info_val,
            Bytes::copy_from_slice(raw_info_bytes),
            trackers,
            web_seeds,
            HashMap::new(),
        )?;
        if let Some(exp) = expected_hash {
            if exp != meta.info_hash {
                return Err(ProtoError::InvalidMeta(
                    "downloaded ut_metadata info_hash mismatch".into(),
                ));
            }
        }
        Ok(meta)
    }

    fn parse_info_dict(
        info: &BVal<'_>,
        raw_info: Bytes,
        trackers: Vec<String>,
        web_seeds: Vec<String>,
        piece_layers: HashMap<[u8; 32], Vec<[u8; 32]>>,
    ) -> Result<Self, ProtoError> {
        let name_bytes = info
            .dict_get(b"name.utf-8")
            .or_else(|| info.dict_get(b"name"))
            .and_then(BVal::as_bytes)
            .ok_or(ProtoError::MissingField("info.name"))?;
        let name = checked_name(name_bytes)?;

        let piece_length_u64 = info
            .dict_get(b"piece length")
            .and_then(BVal::as_u64)
            .ok_or(ProtoError::MissingField("info.piece length"))?;
        if piece_length_u64 == 0 || piece_length_u64 > (256 * 1024 * 1024) {
            return Err(ProtoError::InvalidMeta("invalid piece length".into()));
        }
        let piece_length = piece_length_u64 as u32;

        let meta_version = info
            .dict_get(b"meta version")
            .and_then(BVal::as_int)
            .unwrap_or(1) as u8;

        let is_private = info
            .dict_get(b"private")
            .and_then(BVal::as_int)
            .unwrap_or(0)
            == 1;

        let info_hash_v1 = sha1_bytes(&raw_info);
        let info_hash_v2 = if meta_version == 2 {
            Some(sha256_bytes(&raw_info))
        } else {
            None
        };

        let pieces_opt = info.dict_get(b"pieces").and_then(BVal::as_bytes);
        let mut files = Vec::new();
        let mut offset = 0u64;
        let is_multi_file;

        if let Some(file_list) = info.dict_get(b"files").and_then(BVal::as_list) {
            is_multi_file = true;
            if file_list.is_empty() {
                return Err(ProtoError::InvalidMeta("empty multi-file list".into()));
            }
            for f in file_list {
                let length = f
                    .dict_get(b"length")
                    .and_then(BVal::as_u64)
                    .ok_or(ProtoError::MissingField("files[].length"))?;
                let path_list = f
                    .dict_get(b"path.utf-8")
                    .or_else(|| f.dict_get(b"path"))
                    .and_then(BVal::as_list)
                    .ok_or(ProtoError::MissingField("files[].path"))?;

                if path_list.is_empty() || path_list.len() > 128 {
                    return Err(ProtoError::InvalidMeta("invalid path depth".into()));
                }
                let mut rel = PathBuf::from(&name);
                let mut display_parts = vec![name.clone()];
                for comp in path_list {
                    let raw_c = comp
                        .as_bytes()
                        .ok_or(ProtoError::InvalidMeta("non-bytes path segment".into()))?;
                    let clean = checked_name(raw_c)?;
                    if !clean.is_empty() {
                        rel.push(&clean);
                        display_parts.push(clean);
                    }
                }
                files.push(TorrentFileEntry {
                    path: rel,
                    display_path: display_parts.join("/"),
                    length,
                    offset,
                    pieces_root: None,
                });
                offset = offset
                    .checked_add(length)
                    .ok_or_else(|| ProtoError::InvalidMeta("total torrent size overflow".into()))?;
            }
        } else if let Some(length) = info.dict_get(b"length").and_then(BVal::as_u64) {
            is_multi_file = false;
            files.push(TorrentFileEntry {
                path: PathBuf::from(&name),
                display_path: name.clone(),
                length,
                offset: 0,
                pieces_root: None,
            });
            offset = length;
        } else if let Some(file_tree) = info.dict_get(b"file tree") {
            // BEP 52 BitTorrent v2 hierarchical `file tree`
            let mut prefix_rel = PathBuf::from(&name);
            let mut prefix_disp = vec![name.clone()];
            collect_v2_file_tree(
                file_tree,
                &mut prefix_rel,
                &mut prefix_disp,
                &mut files,
                &mut offset,
            )?;
            if files.is_empty() {
                return Err(ProtoError::InvalidMeta("empty BEP 52 file tree".into()));
            }
            is_multi_file = files.len() > 1;
        } else {
            return Err(ProtoError::MissingField(
                "info.length / info.files / info.file tree",
            ));
        }

        let mut unique = std::collections::HashSet::new();
        for f in &files {
            if !unique.insert(f.display_path.to_lowercase()) {
                return Err(ProtoError::InvalidMeta("duplicate filename".into()));
            }
        }
        for f in &files {
            for (i, _) in f.display_path.match_indices('/') {
                if unique.contains(&f.display_path[..i].to_lowercase()) {
                    return Err(ProtoError::InvalidMeta("file/directory conflict".into()));
                }
            }
        }
        let (info_hash, pieces) = if let Some(pieces_raw) = pieces_opt {
            if pieces_raw.is_empty() || !pieces_raw.len().is_multiple_of(20) {
                return Err(ProtoError::InvalidMeta(
                    "info.pieces length must be a non-zero multiple of 20".into(),
                ));
            }
            let pieces: Vec<[u8; 20]> = pieces_raw.as_chunks::<20>().0.to_vec();
            let expected_pieces = if offset == 0 {
                1
            } else {
                offset.div_ceil(piece_length as u64) as usize
            };
            if expected_pieces != pieces.len() {
                return Err(ProtoError::InvalidMeta(format!(
                    "piece count mismatch: expected {expected_pieces}, got {}",
                    pieces.len()
                )));
            }
            (info_hash_v1, pieces)
        } else if meta_version == 2 {
            // Pure v2 torrent: truncated SHA-256 infohash + synthetic piece slot descriptors
            let mut truncated = [0u8; 20];
            if let Some(h2) = info_hash_v2 {
                truncated.copy_from_slice(&h2[..20]);
            }
            let count = if offset == 0 {
                1
            } else {
                offset.div_ceil(piece_length as u64) as usize
            };
            let synthetic = vec![[0u8; 20]; count];
            (truncated, synthetic)
        } else {
            return Err(ProtoError::MissingField("info.pieces"));
        };

        Ok(Self {
            info_hash,
            info_hash_v2,
            meta_version,
            raw_info,
            name,
            piece_length,
            pieces,
            piece_layers,
            files,
            total_length: offset,
            trackers,
            web_seeds,
            is_private,
            is_multi_file,
        })
    }

    pub fn info_hash_hex(&self) -> String {
        hex::encode(self.info_hash)
    }

    pub fn num_pieces(&self) -> usize {
        self.pieces.len()
    }

    pub fn piece_size(&self, piece_index: u32) -> u32 {
        let idx = piece_index as usize;
        if idx + 1 < self.pieces.len() {
            self.piece_length
        } else if idx + 1 == self.pieces.len() {
            let rem = self.total_length % (self.piece_length as u64);
            if rem == 0 {
                if self.total_length == 0 {
                    0
                } else {
                    self.piece_length
                }
            } else {
                rem as u32
            }
        } else {
            0
        }
    }

    pub fn blocks_in_piece(&self, piece_index: u32) -> u32 {
        let size = self.piece_size(piece_index);
        size.div_ceil(BLOCK_SIZE)
    }

    pub fn block_spec(&self, piece_index: u32, block_index: u32) -> Option<(u32, u32)> {
        let psize = self.piece_size(piece_index);
        let begin = block_index.checked_mul(BLOCK_SIZE)?;
        if begin >= psize {
            return None;
        }
        let len = (psize - begin).min(BLOCK_SIZE);
        Some((begin, len))
    }

    /// Verify a piece buffer against either SHA-1 (v1/hybrid) or BEP 52 Merkle SHA-256 layer (pure v2).
    pub fn verify_piece_bytes(&self, piece_index: u32, data: &[u8]) -> bool {
        let idx = piece_index as usize;
        if idx >= self.pieces.len() {
            return false;
        }
        if self.meta_version == 2 && self.pieces[idx] == [0u8; 20] {
            let p_start = (piece_index as u64) * (self.piece_length as u64);
            let p_end = p_start + (data.len() as u64);
            let overlapping: Vec<&TorrentFileEntry> = self
                .files
                .iter()
                .filter(|f| f.length > 0 && f.offset < p_end && (f.offset + f.length) > p_start)
                .collect();
            if overlapping.len() == 1 {
                let f = overlapping[0];
                if let Some(root_hash) = f.pieces_root {
                    if p_start >= f.offset
                        && (p_start - f.offset).is_multiple_of(self.piece_length as u64)
                    {
                        let piece_root = compute_merkle_root_16k(data);
                        if f.length <= self.piece_length as u64
                            && p_start == f.offset
                            && data.len() as u64 == f.length
                        {
                            return piece_root == root_hash;
                        }
                        if let Some(layer) = self.piece_layers.get(&root_hash) {
                            let local_idx =
                                ((p_start - f.offset) / (self.piece_length as u64)) as usize;
                            if let Some(&expected) = layer.get(local_idx) {
                                return piece_root == expected;
                            }
                        }
                    }
                }
            }
            if let Some(root_hash) = self.files.first().and_then(|f| f.pieces_root) {
                let piece_root = compute_merkle_root_16k(data);
                if self.files.len() == 1 && data.len() as u64 == self.total_length {
                    return piece_root == root_hash;
                }
                if let Some(layer) = self.piece_layers.get(&root_hash) {
                    if let Some(&expected) = layer.get(idx) {
                        return piece_root == expected;
                    }
                }
            }
            // Never accept unverified v2 pieces when piece_layers/pieces_root cannot verify them.
            return false;
        }
        sha1_bytes(data) == self.pieces[idx]
    }

    /// Build canonical `.torrent` bytes for testing or exporting.
    pub fn build_torrent_bytes(
        name: &str,
        piece_length: u32,
        files_data: &[(&[&str], &[u8])],
        trackers: &[&str],
        web_seeds: &[&str],
    ) -> Vec<u8> {
        let mut concat = Vec::new();
        for (_, data) in files_data {
            concat.extend_from_slice(data);
        }
        let mut pieces_concat = Vec::new();
        for chunk in concat.chunks(piece_length as usize) {
            pieces_concat.extend_from_slice(&sha1_bytes(chunk));
        }

        let mut info = BOwned::dict();
        info.insert("name", BOwned::str(name));
        info.insert("piece length", BOwned::Int(piece_length as i64));
        info.insert("pieces", BOwned::Bytes(pieces_concat));

        if files_data.len() == 1 && files_data[0].0.is_empty() {
            info.insert("length", BOwned::Int(files_data[0].1.len() as i64));
        } else {
            let mut list = Vec::new();
            for (path_parts, bytes) in files_data {
                let mut fdict = BOwned::dict();
                fdict.insert("length", BOwned::Int(bytes.len() as i64));
                fdict.insert(
                    "path",
                    BOwned::List(path_parts.iter().map(BOwned::str).collect()),
                );
                list.push(fdict);
            }
            info.insert("files", BOwned::List(list));
        }

        let mut root = BOwned::dict();
        if let Some(first) = trackers.first() {
            root.insert("announce", BOwned::str(first));
            let tiers = trackers
                .iter()
                .map(|t| BOwned::List(vec![BOwned::str(t)]))
                .collect();
            root.insert("announce-list", BOwned::List(tiers));
        }
        if !web_seeds.is_empty() {
            root.insert(
                "url-list",
                BOwned::List(web_seeds.iter().map(BOwned::str).collect()),
            );
        }
        root.insert("info", info);
        root.encode()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TorrentFormat {
    V1,
    V2,
    Hybrid,
}

#[derive(Debug, Clone)]
pub struct CreateTorrentSpec {
    pub source_path: PathBuf,
    pub piece_length: u32,
    pub format: TorrentFormat,
    pub trackers: Vec<String>,
    pub web_seeds: Vec<String>,
    pub is_private: bool,
    pub comment: Option<String>,
}

/// Create a `.torrent` file (v1, BEP 52 v2, or hybrid) directly from a disk file or directory.
pub fn create_torrent_from_path(
    spec: &CreateTorrentSpec,
) -> Result<(Vec<u8>, TorrentMeta), ProtoError> {
    if !spec.source_path.exists() {
        return Err(ProtoError::InvalidMeta(
            "wybrana ścieżka źródłowa nie istnieje".into(),
        ));
    }

    let raw_name = spec
        .source_path
        .file_name()
        .and_then(|n| n.to_str())
        .map(sanitize_component)
        .unwrap_or_else(|| "torrent".to_string());

    let mut source_files: Vec<(Vec<String>, PathBuf, u64)> = Vec::new();
    let is_single_file = spec.source_path.is_file();
    if is_single_file {
        let len = std::fs::metadata(&spec.source_path)?.len();
        source_files.push((Vec::new(), spec.source_path.clone(), len));
    } else {
        collect_source_files_recursive(&spec.source_path, &Vec::new(), &mut source_files)?;
        source_files.sort_by(|a, b| a.0.cmp(&b.0));
    }

    if source_files.is_empty() {
        return Err(ProtoError::InvalidMeta(
            "wybrany folder nie zawiera żadnych plików".into(),
        ));
    }
    let total_bytes: u64 = source_files.iter().map(|(_, _, l)| *l).sum();
    if total_bytes == 0 {
        return Err(ProtoError::InvalidMeta(
            "łączny rozmiar plików musi być większy niż 0 bajtów".into(),
        ));
    }

    let piece_length = if spec.piece_length == 0 {
        auto_piece_length(total_bytes)
    } else {
        spec.piece_length
            .max(16_384)
            .next_power_of_two()
            .min(16 * 1024 * 1024)
    };

    let mut info = BOwned::dict();
    info.insert("name", BOwned::str(&raw_name));
    info.insert("piece length", BOwned::Int(piece_length as i64));
    if spec.is_private {
        info.insert("private", BOwned::Int(1));
    }

    // Build v1 pieces and file descriptors when format is V1 or Hybrid
    if matches!(spec.format, TorrentFormat::V1 | TorrentFormat::Hybrid) {
        let pieces_bytes = compute_v1_pieces_stream(&source_files, piece_length as usize)?;
        info.insert("pieces", BOwned::Bytes(pieces_bytes));

        if is_single_file {
            info.insert("length", BOwned::Int(source_files[0].2 as i64));
        } else {
            let mut list = Vec::with_capacity(source_files.len());
            for (parts, _, len) in &source_files {
                let mut fd = BOwned::dict();
                fd.insert("length", BOwned::Int(*len as i64));
                fd.insert(
                    "path",
                    BOwned::List(parts.iter().map(BOwned::str).collect()),
                );
                list.push(fd);
            }
            info.insert("files", BOwned::List(list));
        }
    }

    // Build BEP 52 v2 file tree + piece layers when format is V2 or Hybrid
    let mut piece_layers_dict = BOwned::dict();
    let mut has_piece_layers = false;
    if matches!(spec.format, TorrentFormat::V2 | TorrentFormat::Hybrid) {
        info.insert("meta version", BOwned::Int(2));
        let mut root_tree = BOwned::dict();

        for (parts, abs_path, len) in &source_files {
            let rel_parts: Vec<String> = if is_single_file {
                vec![raw_name.clone()]
            } else {
                parts.clone()
            };

            let (pieces_root, layer_hashes) =
                compute_v2_file_merkle(abs_path, *len, piece_length as usize)?;

            let mut leaf_meta = BOwned::dict();
            leaf_meta.insert("length", BOwned::Int(*len as i64));
            if *len > 0 {
                leaf_meta.insert("pieces root", BOwned::Bytes(pieces_root.to_vec()));
            }
            let mut leaf_wrapper = BOwned::dict();
            leaf_wrapper.insert("", leaf_meta);
            insert_v2_tree_path(&mut root_tree, &rel_parts, leaf_wrapper);

            if *len > piece_length as u64 && !layer_hashes.is_empty() {
                let mut layer_concat = Vec::with_capacity(layer_hashes.len() * 32);
                for h in layer_hashes {
                    layer_concat.extend_from_slice(&h);
                }
                piece_layers_dict.insert(pieces_root.to_vec(), BOwned::Bytes(layer_concat));
                has_piece_layers = true;
            }
        }
        info.insert("file tree", root_tree);
    }

    let mut root = BOwned::dict();
    let clean_trackers: Vec<String> = spec
        .trackers
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if let Some(first) = clean_trackers.first() {
        root.insert("announce", BOwned::str(first));
        let tiers: Vec<BOwned> = clean_trackers
            .iter()
            .map(|t| BOwned::List(vec![BOwned::str(t)]))
            .collect();
        root.insert("announce-list", BOwned::List(tiers));
    }
    let clean_ws: Vec<String> = spec
        .web_seeds
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if !clean_ws.is_empty() {
        root.insert(
            "url-list",
            BOwned::List(clean_ws.iter().map(BOwned::str).collect()),
        );
    }
    if let Some(ref c) = spec.comment {
        let trimmed = c.trim();
        if !trimmed.is_empty() {
            root.insert("comment", BOwned::str(trimmed));
        }
    }
    root.insert("created by", BOwned::str("TurboTorrent 1.0.0"));
    if has_piece_layers {
        root.insert("piece layers", piece_layers_dict);
    }
    root.insert("info", info);

    let encoded = root.encode();
    let meta = TorrentMeta::from_torrent_bytes(&encoded)?;
    Ok((encoded, meta))
}

fn auto_piece_length(total_bytes: u64) -> u32 {
    if total_bytes <= 4 * 1024 * 1024 {
        32_768
    } else if total_bytes <= 64 * 1024 * 1024 {
        131_072
    } else if total_bytes <= 512 * 1024 * 1024 {
        524_288
    } else if total_bytes <= 2 * 1024 * 1024 * 1024 {
        1_048_576
    } else {
        2_097_152
    }
}

fn collect_source_files_recursive(
    base: &Path,
    prefix: &[String],
    out: &mut Vec<(Vec<String>, PathBuf, u64)>,
) -> Result<(), ProtoError> {
    for entry in std::fs::read_dir(base)? {
        let entry = entry?;
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let mut next_prefix = prefix.to_vec();
        next_prefix.push(file_name);
        if path.is_dir() {
            collect_source_files_recursive(&path, &next_prefix, out)?;
        } else if path.is_file() {
            let len = entry.metadata()?.len();
            out.push((next_prefix, path, len));
        }
    }
    Ok(())
}

fn compute_v1_pieces_stream(
    files: &[(Vec<String>, PathBuf, u64)],
    piece_len: usize,
) -> Result<Vec<u8>, ProtoError> {
    let mut batch: Vec<Vec<u8>> = Vec::with_capacity(64);
    let mut hashes: Vec<[u8; 20]> = Vec::new();
    let mut current = Vec::with_capacity(piece_len);

    for (_, path, _) in files {
        let mut f = std::fs::File::open(path)?;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            let mut offset = 0usize;
            while offset < n {
                let need = piece_len - current.len();
                let take = need.min(n - offset);
                current.extend_from_slice(&buf[offset..offset + take]);
                offset += take;
                if current.len() == piece_len {
                    batch.push(std::mem::replace(
                        &mut current,
                        Vec::with_capacity(piece_len),
                    ));
                    if batch.len() >= 64 {
                        let computed: Vec<[u8; 20]> =
                            batch.par_iter().map(|p| sha1_bytes(p)).collect();
                        hashes.extend(computed);
                        batch.clear();
                    }
                }
            }
        }
    }
    if !current.is_empty() {
        batch.push(current);
    }
    if !batch.is_empty() {
        let computed: Vec<[u8; 20]> = batch.par_iter().map(|p| sha1_bytes(p)).collect();
        hashes.extend(computed);
    }

    let mut out = Vec::with_capacity(hashes.len() * 20);
    for h in hashes {
        out.extend_from_slice(&h);
    }
    Ok(out)
}

fn compute_v2_file_merkle(
    path: &Path,
    len: u64,
    piece_len: usize,
) -> Result<([u8; 32], Vec<[u8; 32]>), ProtoError> {
    if len == 0 {
        return Ok(([0u8; 32], Vec::new()));
    }
    let mut f = std::fs::File::open(path)?;
    let mut piece_roots = Vec::new();
    let mut piece_buf = vec![0u8; piece_len];
    loop {
        let mut filled = 0usize;
        while filled < piece_len {
            let n = f.read(&mut piece_buf[filled..])?;
            if n == 0 {
                break;
            }
            filled += n;
        }
        if filled == 0 {
            break;
        }
        let p_root = compute_merkle_root_16k(&piece_buf[..filled]);
        if piece_roots.is_empty() && len <= piece_len as u64 {
            return Ok((p_root, vec![p_root]));
        }
        piece_roots.push(p_root);
    }

    let root = reduce_merkle_nodes(piece_roots.clone(), [0u8; 32]);
    Ok((root, piece_roots))
}

fn reduce_merkle_nodes(mut nodes: Vec<[u8; 32]>, zero_pad: [u8; 32]) -> [u8; 32] {
    if nodes.is_empty() {
        return zero_pad;
    }
    let next_pow2 = nodes.len().next_power_of_two();
    nodes.resize(next_pow2, zero_pad);
    while nodes.len() > 1 {
        let mut parents = Vec::with_capacity(nodes.len() / 2);
        for pair in nodes.as_chunks::<2>().0 {
            let mut hasher = Sha256::new();
            hasher.update(pair[0]);
            hasher.update(pair[1]);
            parents.push(hasher.finalize().into());
        }
        nodes = parents;
    }
    nodes[0]
}

fn insert_v2_tree_path(node: &mut BOwned, parts: &[String], leaf: BOwned) {
    if parts.is_empty() {
        return;
    }
    if parts.len() == 1 {
        node.insert(parts[0].as_str(), leaf);
        return;
    }
    let BOwned::Dict(map) = node else {
        return;
    };
    let key = parts[0].as_bytes().to_vec();
    let child = map.entry(key).or_insert_with(BOwned::dict);
    insert_v2_tree_path(child, &parts[1..], leaf);
}

/// BEP 52 Merkle SHA-256 tree root over 16 KiB leaf blocks (padded to next power of 2 with zero hashes).
pub fn compute_merkle_root_16k(data: &[u8]) -> [u8; 32] {
    if data.is_empty() {
        return [0u8; 32];
    }
    let mut nodes: Vec<[u8; 32]> = data.chunks(BLOCK_SIZE as usize).map(sha256_bytes).collect();

    let next_pow2 = nodes.len().next_power_of_two();
    nodes.resize(next_pow2, [0u8; 32]);

    while nodes.len() > 1 {
        let mut parents = Vec::with_capacity(nodes.len() / 2);
        for pair in nodes.as_chunks::<2>().0 {
            let mut hasher = Sha256::new();
            hasher.update(pair[0]);
            hasher.update(pair[1]);
            parents.push(hasher.finalize().into());
        }
        nodes = parents;
    }
    nodes[0]
}

fn collect_v2_file_tree(
    node: &BVal<'_>,
    rel: &mut PathBuf,
    disp: &mut Vec<String>,
    out_files: &mut Vec<TorrentFileEntry>,
    offset: &mut u64,
) -> Result<(), ProtoError> {
    let BVal::Dict(entries) = node else {
        return Err(ProtoError::InvalidMeta(
            "BEP 52 file tree node must be dict".into(),
        ));
    };
    for (k, val, _) in entries {
        if k.is_empty() {
            let length = val
                .dict_get(b"length")
                .and_then(BVal::as_u64)
                .ok_or(ProtoError::MissingField("file tree leaf length"))?;
            let pieces_root = val
                .dict_get(b"pieces root")
                .and_then(BVal::as_bytes)
                .and_then(|b| {
                    if b.len() == 32 {
                        let mut arr = [0u8; 32];
                        arr.copy_from_slice(b);
                        Some(arr)
                    } else {
                        None
                    }
                });
            out_files.push(TorrentFileEntry {
                path: rel.clone(),
                display_path: disp.join("/"),
                length,
                offset: *offset,
                pieces_root,
            });
            *offset = offset
                .checked_add(length)
                .ok_or_else(|| ProtoError::InvalidMeta("total torrent size overflow".into()))?;
        } else {
            let seg = checked_name(k)?;
            rel.push(&seg);
            disp.push(seg);
            collect_v2_file_tree(val, rel, disp, out_files, offset)?;
            rel.pop();
            disp.pop();
        }
    }
    Ok(())
}

fn checked_name(bytes: &[u8]) -> Result<String, ProtoError> {
    let raw = std::str::from_utf8(bytes)
        .map_err(|_| ProtoError::InvalidMeta("invalid filename encoding".into()))?;
    let base = raw
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    let reserved = matches!(
        base.as_str(),
        "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        base.strip_prefix(prefix)
            .is_some_and(|s| s.chars().count() == 1 && s.chars().all(|c| c.is_numeric()))
    });
    if raw.is_empty()
        || raw.len() > 255
        || raw.ends_with(['.', ' '])
        || raw
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        || reserved
    {
        return Err(ProtoError::InvalidMeta("unsafe filename".into()));
    }
    Ok(raw.into())
}
#[test]
fn portable_path_validation() {
    for s in [
        "..", ".", "a/b", "a\\b", "C:", "a:stream", "CON.txt", "nul", "x.", "LPT2.dat", ".. ",
    ] {
        assert!(checked_name(s.as_bytes()).is_err())
    }
    assert!(checked_name("zdjęcie.png".as_bytes()).is_ok());
}
fn sanitize_component(raw: &str) -> String {
    let filtered: String = raw
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '\0' => '_',
            _ => c,
        })
        .collect();
    let trimmed = filtered.trim().trim_matches('.');
    if trimmed.is_empty() || trimmed == ".." {
        "file".to_string()
    } else {
        trimmed.to_string()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MagnetUri {
    pub info_hash: [u8; 20],
    pub display_name: Option<String>,
    pub trackers: Vec<String>,
    pub web_seeds: Vec<String>,
    pub peers: Vec<SocketAddr>,
}

impl MagnetUri {
    pub fn parse(uri: &str) -> Result<Self, ProtoError> {
        let parsed =
            Url::parse(uri.trim()).map_err(|e| ProtoError::InvalidMagnet(e.to_string()))?;
        if parsed.scheme() != "magnet" {
            return Err(ProtoError::InvalidMagnet("scheme must be magnet:".into()));
        }

        let mut info_hash: Option<[u8; 20]> = None;
        let mut display_name = None;
        let mut trackers = Vec::new();
        let mut web_seeds = Vec::new();
        let mut peers = Vec::new();

        for (k, v) in parsed.query_pairs() {
            match k.as_ref() {
                "xt" => {
                    if let Some(rest) = v.strip_prefix("urn:btih:") {
                        let hash = decode_btih(rest.trim())?;
                        info_hash = Some(hash);
                    } else if let Some(rest_v2) = v.strip_prefix("urn:btmh:1220") {
                        // BEP 52 v2 magnet hash (multihash 0x12 0x20 + 64 hex chars): truncate to 20 bytes
                        let trimmed = rest_v2.trim();
                        if trimmed.len() == 64 {
                            if let Ok(raw) = hex::decode(trimmed) {
                                let mut arr = [0u8; 20];
                                arr.copy_from_slice(&raw[..20]);
                                info_hash = Some(arr);
                            }
                        }
                    }
                }
                "dn" => {
                    if !v.trim().is_empty() {
                        display_name = Some(sanitize_component(&v));
                    }
                }
                "tr" => {
                    let s = v.trim().to_string();
                    if !s.is_empty() && !trackers.contains(&s) {
                        trackers.push(s);
                    }
                }
                "ws" => {
                    let s = v.trim().to_string();
                    if !s.is_empty() && !web_seeds.contains(&s) {
                        web_seeds.push(s);
                    }
                }
                "x.pe" => {
                    if let Ok(addr) = v.trim().parse::<SocketAddr>() {
                        if !peers.contains(&addr) {
                            peers.push(addr);
                        }
                    }
                }
                _ => {}
            }
        }

        let info_hash = info_hash
            .ok_or_else(|| ProtoError::InvalidMagnet("missing xt=urn:btih:<hash>".into()))?;

        Ok(Self {
            info_hash,
            display_name,
            trackers,
            web_seeds,
            peers,
        })
    }

    pub fn info_hash_hex(&self) -> String {
        hex::encode(self.info_hash)
    }
}

fn decode_btih(s: &str) -> Result<[u8; 20], ProtoError> {
    if s.len() == 40 {
        let bytes = hex::decode(s).map_err(|e| ProtoError::InvalidMagnet(e.to_string()))?;
        let mut out = [0u8; 20];
        out.copy_from_slice(&bytes);
        Ok(out)
    } else if s.len() == 32 {
        decode_base32_20(s)
    } else {
        Err(ProtoError::InvalidMagnet(format!(
            "btih hash must be 40 hex or 32 base32 chars, got {}",
            s.len()
        )))
    }
}

fn decode_base32_20(s: &str) -> Result<[u8; 20], ProtoError> {
    let mut acc: u64 = 0;
    let mut bits: u32 = 0;
    let mut out = [0u8; 20];
    let mut idx = 0;

    for ch in s.chars() {
        let val: u64 = match ch.to_ascii_uppercase() {
            'A'..='Z' => (ch.to_ascii_uppercase() as u8 - b'A') as u64,
            '2'..='7' => (ch as u8 - b'2' + 26) as u64,
            _ => {
                return Err(ProtoError::InvalidMagnet(format!(
                    "invalid base32 char '{ch}'"
                )))
            }
        };
        acc = (acc << 5) | val;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            if idx < 20 {
                out[idx] = ((acc >> bits) & 0xFF) as u8;
                idx += 1;
            }
        }
    }
    if idx != 20 {
        return Err(ProtoError::InvalidMagnet("incomplete base32 btih".into()));
    }
    Ok(out)
}

pub fn parse_compact_ipv4(bytes: &[u8]) -> Vec<SocketAddr> {
    bytes
        .as_chunks::<6>()
        .0
        .iter()
        .filter_map(|c| {
            let ip = Ipv4Addr::new(c[0], c[1], c[2], c[3]);
            let port = u16::from_be_bytes([c[4], c[5]]);
            if port == 0 || ip.is_unspecified() {
                None
            } else {
                Some(SocketAddr::V4(SocketAddrV4::new(ip, port)))
            }
        })
        .collect()
}

pub fn parse_compact_ipv6(bytes: &[u8]) -> Vec<SocketAddr> {
    bytes
        .as_chunks::<18>()
        .0
        .iter()
        .filter_map(|c| {
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&c[0..16]);
            let ip = Ipv6Addr::from(octets);
            let port = u16::from_be_bytes([c[16], c[17]]);
            if port == 0 || ip.is_unspecified() {
                None
            } else {
                Some(SocketAddr::V6(SocketAddrV6::new(ip, port, 0, 0)))
            }
        })
        .collect()
}

pub fn encode_compact_ipv4(peers: &[SocketAddr]) -> Vec<u8> {
    let mut out = Vec::with_capacity(peers.len() * 6);
    for addr in peers {
        if let SocketAddr::V4(v4) = addr {
            out.extend_from_slice(&v4.ip().octets());
            out.extend_from_slice(&v4.port().to_be_bytes());
        }
    }
    out
}
