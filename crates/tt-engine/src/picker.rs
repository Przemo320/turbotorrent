use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::{Bytes, BytesMut};
use tt_proto::{BitField, TorrentMeta, BLOCK_SIZE};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockRequest {
    pub piece: u32,
    pub begin: u32,
    pub length: u32,
}

#[derive(Debug)]
struct ActivePiece {
    num_blocks: usize,
    data: BytesMut,
    received: Vec<bool>,
    received_count: usize,
    in_flight_owners: Vec<Vec<u64>>,
    requested_at: Vec<Option<Instant>>,
    contributors: HashSet<u64>,
}

impl ActivePiece {
    fn new(piece_size: u32) -> Self {
        let num_blocks = piece_size.div_ceil(BLOCK_SIZE) as usize;
        Self {
            num_blocks,
            data: BytesMut::zeroed(piece_size as usize),
            received: vec![false; num_blocks],
            received_count: 0,
            in_flight_owners: vec![Vec::new(); num_blocks],
            requested_at: vec![None; num_blocks],
            contributors: HashSet::new(),
        }
    }

    fn is_complete(&self) -> bool {
        self.received_count == self.num_blocks
    }
}

#[derive(Debug)]
pub struct BlockOutcome {
    pub cancel_peers: Vec<(u64, BlockRequest)>,
    pub completed_piece: Option<(u32, Bytes)>,
    pub completed_contributors: Vec<u64>,
}

/// Rarest-First & Sequential Streaming Piece Picker with per-file priorities (`0`, `1`, `7`),
/// bad-peer contributor tracking, and automatic **Fast Endgame Mode**.
pub struct PiecePicker {
    meta: Arc<TorrentMeta>,
    have: BitField,
    wanted: BitField,
    selected_files: Vec<bool>,
    file_priorities: Vec<u8>,
    piece_priorities: Vec<u8>,
    media_edge_pieces: HashSet<u32>,
    sequential: bool,
    verifying: Vec<bool>,
    availability: Vec<u32>,
    active: HashMap<u32, ActivePiece>,
    endgame: bool,
}

impl PiecePicker {
    pub fn new(
        meta: Arc<TorrentMeta>,
        initial_have: BitField,
        selected_indices: Option<&[usize]>,
        sequential: bool,
    ) -> Self {
        Self::new_with_priorities(meta, initial_have, selected_indices, None, sequential)
    }

    pub fn new_with_priorities(
        meta: Arc<TorrentMeta>,
        initial_have: BitField,
        selected_indices: Option<&[usize]>,
        file_priorities: Option<&[u8]>,
        sequential: bool,
    ) -> Self {
        let n = meta.num_pieces();
        let fc = meta.files.len();
        let mut picker = Self {
            meta: Arc::clone(&meta),
            have: initial_have,
            wanted: BitField::new_full(n),
            selected_files: vec![true; fc],
            file_priorities: vec![1; fc],
            piece_priorities: vec![1; n],
            media_edge_pieces: HashSet::new(),
            sequential,
            verifying: vec![false; n],
            availability: vec![0; n],
            active: HashMap::new(),
            endgame: false,
        };
        if let Some(prios) = file_priorities {
            picker.set_file_priorities(prios);
        } else if let Some(sel) = selected_indices {
            picker.set_selected_files(sel);
        } else {
            picker.recompute_wanted_and_priorities();
        }
        picker.refresh_endgame_flag();
        picker
    }

    pub fn bitfield(&self) -> &BitField {
        &self.have
    }

    pub fn set_have_bitfield(&mut self, bf: BitField) {
        self.have = bf;
        self.active.clear();
        self.verifying.fill(false);
        self.refresh_endgame_flag();
    }

    pub fn is_sequential(&self) -> bool {
        self.sequential
    }

    pub fn set_sequential(&mut self, seq: bool) {
        self.sequential = seq;
    }

    pub fn selected_files(&self) -> &[bool] {
        &self.selected_files
    }

    pub fn file_priorities(&self) -> &[u8] {
        &self.file_priorities
    }

    pub fn set_selected_files(&mut self, indices: &[usize]) {
        let sel_set: HashSet<usize> = indices.iter().copied().collect();
        for (idx, p) in self.file_priorities.iter_mut().enumerate() {
            if sel_set.contains(&idx) {
                if *p == 0 {
                    *p = 1;
                }
            } else {
                *p = 0;
            }
        }
        self.recompute_wanted_and_priorities();
    }

    pub fn set_file_priorities(&mut self, priorities: &[u8]) {
        for (idx, slot) in self.file_priorities.iter_mut().enumerate() {
            let raw = priorities.get(idx).copied().unwrap_or(1);
            *slot = match raw {
                0 => 0,
                7 => 7,
                _ => 1,
            };
        }
        self.recompute_wanted_and_priorities();
    }

    fn recompute_wanted_and_priorities(&mut self) {
        let n = self.meta.num_pieces();
        let mut new_wanted = BitField::new_empty(n);
        self.piece_priorities.fill(0);
        let p_len = self.meta.piece_length as u64;

        for (file_idx, f) in self.meta.files.iter().enumerate() {
            let prio = self.file_priorities.get(file_idx).copied().unwrap_or(1);
            let is_sel = prio > 0;
            if let Some(s) = self.selected_files.get_mut(file_idx) {
                *s = is_sel;
            }
            if !is_sel || f.length == 0 || p_len == 0 {
                continue;
            }
            let first_piece = (f.offset / p_len) as usize;
            let last_piece = ((f.offset + f.length - 1) / p_len) as usize;
            let end_piece = last_piece.min(n.saturating_sub(1));
            for (p, slot) in self
                .piece_priorities
                .iter_mut()
                .enumerate()
                .take(end_piece + 1)
                .skip(first_piece)
            {
                new_wanted.set(p, true);
                if prio > *slot {
                    *slot = prio;
                }
            }
        }
        self.wanted = new_wanted;
        self.rebuild_media_edge_pieces();
        self.refresh_endgame_flag();
    }

    fn rebuild_media_edge_pieces(&mut self) {
        self.media_edge_pieces.clear();
        let p_len = self.meta.piece_length as u64;
        if p_len == 0 {
            return;
        }
        let n = self.meta.num_pieces();
        for (idx, f) in self.meta.files.iter().enumerate() {
            if !self.selected_files.get(idx).copied().unwrap_or(false) || f.length == 0 {
                continue;
            }
            let lower = f.display_path.to_ascii_lowercase();
            let is_media = [
                ".mp4", ".mkv", ".webm", ".avi", ".mov", ".m4v", ".mp3", ".flac",
            ]
            .iter()
            .any(|ext| lower.ends_with(ext));
            if !is_media {
                continue;
            }
            let first = (f.offset / p_len) as u32;
            let last = ((f.offset + f.length - 1) / p_len) as u32;
            self.media_edge_pieces.insert(first);
            if first < last && ((first + 1) as usize) < n {
                self.media_edge_pieces.insert(first + 1);
            }
            self.media_edge_pieces.insert(last);
        }
    }

    pub fn is_complete(&self) -> bool {
        let mut any_wanted = false;
        for idx in 0..self.meta.num_pieces() {
            if self.wanted.has(idx) {
                any_wanted = true;
                if !self.have.has(idx) {
                    return false;
                }
            }
        }
        any_wanted || self.meta.num_pieces() > 0
    }

    pub fn is_endgame(&self) -> bool {
        self.endgame
    }

    pub fn completed_pieces(&self) -> usize {
        self.have.count_ones()
    }

    pub fn wanted_total_bytes(&self) -> u64 {
        let mut sum = 0u64;
        for (idx, f) in self.meta.files.iter().enumerate() {
            if self.selected_files.get(idx).copied().unwrap_or(true) {
                sum += f.length;
            }
        }
        sum
    }

    pub fn verified_bytes(&self) -> u64 {
        let mut total = 0u64;
        for idx in 0..self.meta.num_pieces() {
            if self.have.has(idx) && self.wanted.has(idx) {
                total += self.meta.piece_size(idx as u32) as u64;
            }
        }
        total.min(self.wanted_total_bytes().max(self.meta.total_length))
    }

    pub fn total_in_flight_blocks(&self) -> usize {
        self.active
            .values()
            .flat_map(|ap| ap.in_flight_owners.iter())
            .map(Vec::len)
            .sum()
    }

    pub fn add_peer_bitfield(&mut self, peer_bf: &BitField) {
        for idx in 0..self.meta.num_pieces() {
            if peer_bf.has(idx) {
                self.availability[idx] = self.availability[idx].saturating_add(1);
            }
        }
    }

    pub fn remove_peer_bitfield(&mut self, peer_bf: &BitField, peer_uid: u64) {
        for idx in 0..self.meta.num_pieces() {
            if peer_bf.has(idx) {
                self.availability[idx] = self.availability[idx].saturating_sub(1);
            }
        }
        self.release_peer_requests(peer_uid);
    }

    pub fn add_peer_have(&mut self, piece: u32) {
        if let Some(slot) = self.availability.get_mut(piece as usize) {
            *slot = slot.saturating_add(1);
        }
    }

    pub fn peer_has_interesting_piece(&self, peer_bf: &BitField) -> bool {
        for idx in 0..self.meta.num_pieces() {
            if self.wanted.has(idx)
                && !self.have.has(idx)
                && !self.verifying[idx]
                && peer_bf.has(idx)
            {
                return true;
            }
        }
        false
    }

    pub fn release_peer_requests(&mut self, peer_uid: u64) {
        for ap in self.active.values_mut() {
            for (blk_idx, owners) in ap.in_flight_owners.iter_mut().enumerate() {
                owners.retain(|&id| id != peer_uid);
                if owners.is_empty() {
                    ap.requested_at[blk_idx] = None;
                }
            }
        }
    }

    pub fn release_all_requests(&mut self) {
        for ap in self.active.values_mut() {
            for owners in &mut ap.in_flight_owners {
                owners.clear();
            }
            ap.requested_at.fill(None);
        }
    }

    pub fn release_single_request(&mut self, peer_uid: u64, req: BlockRequest) {
        if let Some(ap) = self.active.get_mut(&req.piece) {
            let blk_idx = (req.begin / BLOCK_SIZE) as usize;
            if let Some(owners) = ap.in_flight_owners.get_mut(blk_idx) {
                owners.retain(|&id| id != peer_uid);
                if owners.is_empty() {
                    ap.requested_at[blk_idx] = None;
                }
            }
        }
    }

    pub fn pick_blocks(
        &mut self,
        peer_uid: u64,
        peer_bf: &BitField,
        max_count: usize,
    ) -> Vec<BlockRequest> {
        if max_count == 0 || self.is_complete() {
            return Vec::new();
        }
        self.refresh_endgame_flag();

        let mut picked = Vec::with_capacity(max_count);
        let now = Instant::now();

        // Pass 1: Assign unassigned blocks from already-active pieces (respecting file priorities)
        let mut active_keys: Vec<u32> = self
            .active
            .keys()
            .copied()
            .filter(|&p| self.wanted.has(p as usize))
            .collect();
        if self.sequential {
            active_keys.sort_by_key(|&p| {
                let pr = self.piece_priorities.get(p as usize).copied().unwrap_or(1);
                (Reverse(pr), p)
            });
        } else {
            active_keys.sort_by_key(|&p| {
                let pr = self.piece_priorities.get(p as usize).copied().unwrap_or(1);
                let av = self
                    .availability
                    .get(p as usize)
                    .copied()
                    .unwrap_or(u32::MAX);
                (Reverse(pr), av)
            });
        }

        for piece_idx in active_keys {
            if picked.len() >= max_count {
                break;
            }
            if !peer_bf.has(piece_idx as usize) || self.verifying[piece_idx as usize] {
                continue;
            }
            if let Some(ap) = self.active.get_mut(&piece_idx) {
                for blk_idx in 0..ap.num_blocks {
                    if picked.len() >= max_count {
                        break;
                    }
                    if ap.received[blk_idx] {
                        continue;
                    }
                    let owners = &mut ap.in_flight_owners[blk_idx];
                    if owners.is_empty() {
                        owners.push(peer_uid);
                        ap.requested_at[blk_idx] = Some(now);
                        if let Some((begin, length)) =
                            self.meta.block_spec(piece_idx, blk_idx as u32)
                        {
                            picked.push(BlockRequest {
                                piece: piece_idx,
                                begin,
                                length,
                            });
                        }
                    }
                }
            }
        }

        // Pass 2: Start new pieces (High priority first -> Sequential OR Rarest-First)
        if picked.len() < max_count {
            let candidates: Vec<u32> = if self.sequential {
                let mut list: Vec<(Reverse<u8>, u8, u32)> = (0..self.meta.num_pieces())
                    .filter(|&idx| {
                        self.wanted.has(idx)
                            && !self.have.has(idx)
                            && !self.verifying[idx]
                            && !self.active.contains_key(&(idx as u32))
                            && peer_bf.has(idx)
                    })
                    .map(|idx| {
                        let p = idx as u32;
                        let pr = self.piece_priorities.get(idx).copied().unwrap_or(1);
                        let tier = if self.media_edge_pieces.contains(&p) {
                            0u8
                        } else {
                            1u8
                        };
                        (Reverse(pr), tier, p)
                    })
                    .collect();
                list.sort_unstable();
                list.into_iter().map(|(_, _, p)| p).collect()
            } else {
                let mut list: Vec<(Reverse<u8>, u32, u32)> = (0..self.meta.num_pieces())
                    .filter(|&idx| {
                        self.wanted.has(idx)
                            && !self.have.has(idx)
                            && !self.verifying[idx]
                            && !self.active.contains_key(&(idx as u32))
                            && peer_bf.has(idx)
                    })
                    .map(|idx| {
                        let pr = self.piece_priorities.get(idx).copied().unwrap_or(1);
                        (Reverse(pr), self.availability[idx], idx as u32)
                    })
                    .collect();
                list.sort_unstable();
                list.into_iter().map(|(_, _, p)| p).collect()
            };

            for piece_idx in candidates {
                if picked.len() >= max_count {
                    break;
                }
                let psize = self.meta.piece_size(piece_idx);
                let mut ap = ActivePiece::new(psize);
                for blk_idx in 0..ap.num_blocks {
                    if picked.len() >= max_count {
                        break;
                    }
                    ap.in_flight_owners[blk_idx].push(peer_uid);
                    ap.requested_at[blk_idx] = Some(now);
                    if let Some((begin, length)) = self.meta.block_spec(piece_idx, blk_idx as u32) {
                        picked.push(BlockRequest {
                            piece: piece_idx,
                            begin,
                            length,
                        });
                    }
                }
                self.active.insert(piece_idx, ap);
            }
        }

        // Pass 2.5: Straggler Stealing (rescue slow/stalled blocks after 2.0s)
        if picked.len() < max_count && !self.endgame {
            let stale_after = Duration::from_millis(2000);
            let active_keys: Vec<u32> = self.active.keys().copied().collect();
            for piece_idx in active_keys {
                if picked.len() >= max_count {
                    break;
                }
                if !self.wanted.has(piece_idx as usize)
                    || !peer_bf.has(piece_idx as usize)
                    || self.verifying[piece_idx as usize]
                {
                    continue;
                }
                if let Some(ap) = self.active.get_mut(&piece_idx) {
                    for blk_idx in 0..ap.num_blocks {
                        if picked.len() >= max_count {
                            break;
                        }
                        if ap.received[blk_idx] {
                            continue;
                        }
                        let is_stale = ap.requested_at[blk_idx]
                            .map(|t0| now.duration_since(t0) > stale_after)
                            .unwrap_or(false);
                        let owners = &mut ap.in_flight_owners[blk_idx];
                        if is_stale && !owners.contains(&peer_uid) && owners.len() < 3 {
                            owners.push(peer_uid);
                            ap.requested_at[blk_idx] = Some(now);
                            if let Some((begin, length)) =
                                self.meta.block_spec(piece_idx, blk_idx as u32)
                            {
                                picked.push(BlockRequest {
                                    piece: piece_idx,
                                    begin,
                                    length,
                                });
                            }
                        }
                    }
                }
            }
        }

        // Pass 3: Fast Endgame Mode
        if self.endgame && picked.len() < max_count {
            let active_endgame: Vec<u32> = self.active.keys().copied().collect();
            for piece_idx in active_endgame {
                if picked.len() >= max_count {
                    break;
                }
                if !self.wanted.has(piece_idx as usize)
                    || !peer_bf.has(piece_idx as usize)
                    || self.verifying[piece_idx as usize]
                {
                    continue;
                }
                if let Some(ap) = self.active.get_mut(&piece_idx) {
                    for blk_idx in 0..ap.num_blocks {
                        if picked.len() >= max_count {
                            break;
                        }
                        if ap.received[blk_idx] {
                            continue;
                        }
                        let owners = &mut ap.in_flight_owners[blk_idx];
                        if !owners.contains(&peer_uid) && owners.len() < 4 {
                            owners.push(peer_uid);
                            if let Some((begin, length)) =
                                self.meta.block_spec(piece_idx, blk_idx as u32)
                            {
                                picked.push(BlockRequest {
                                    piece: piece_idx,
                                    begin,
                                    length,
                                });
                            }
                        }
                    }
                }
            }
        }

        self.refresh_endgame_flag();
        picked
    }

    pub fn pick_webseed_piece(&mut self) -> Option<u32> {
        let idx = (0..self.meta.num_pieces())
            .filter(|&i| {
                self.wanted.has(i)
                    && !self.have.has(i)
                    && !self.verifying[i]
                    && !self.active.contains_key(&(i as u32))
            })
            .min_by_key(|&i| {
                let pr = self.piece_priorities.get(i).copied().unwrap_or(1);
                let edge_tier = if self.sequential && self.media_edge_pieces.contains(&(i as u32)) {
                    0u8
                } else {
                    1u8
                };
                (Reverse(pr), edge_tier, i)
            })?;
        self.verifying[idx] = true;
        Some(idx as u32)
    }

    pub fn receive_block(
        &mut self,
        from_peer_uid: u64,
        piece: u32,
        begin: u32,
        block: &[u8],
    ) -> BlockOutcome {
        let mut cancel_peers = Vec::new();
        let idx = piece as usize;
        if idx >= self.meta.num_pieces() || self.have.has(idx) || self.verifying[idx] {
            return BlockOutcome {
                cancel_peers,
                completed_piece: None,
                completed_contributors: Vec::new(),
            };
        }
        if !begin.is_multiple_of(BLOCK_SIZE) {
            return BlockOutcome {
                cancel_peers,
                completed_piece: None,
                completed_contributors: Vec::new(),
            };
        }
        let blk_idx = (begin / BLOCK_SIZE) as usize;
        let Some((expected_begin, expected_len)) = self.meta.block_spec(piece, blk_idx as u32)
        else {
            return BlockOutcome {
                cancel_peers,
                completed_piece: None,
                completed_contributors: Vec::new(),
            };
        };
        if expected_begin != begin || block.len() != expected_len as usize {
            return BlockOutcome {
                cancel_peers,
                completed_piece: None,
                completed_contributors: Vec::new(),
            };
        }

        let psize = self.meta.piece_size(piece);
        let ap = self
            .active
            .entry(piece)
            .or_insert_with(|| ActivePiece::new(psize));

        if !ap.received[blk_idx] {
            let start = begin as usize;
            let end = start + block.len();
            ap.data[start..end].copy_from_slice(block);
            ap.received[blk_idx] = true;
            ap.received_count += 1;
            ap.contributors.insert(from_peer_uid);

            let req = BlockRequest {
                piece,
                begin,
                length: expected_len,
            };
            for &other_uid in &ap.in_flight_owners[blk_idx] {
                if other_uid != from_peer_uid {
                    cancel_peers.push((other_uid, req));
                }
            }
            ap.in_flight_owners[blk_idx].clear();
            ap.requested_at[blk_idx] = None;
        }

        let (completed_piece, completed_contributors) = if ap.is_complete() {
            let finished = self.active.remove(&piece).unwrap();
            self.verifying[idx] = true;
            let contribs: Vec<u64> = finished.contributors.into_iter().collect();
            (Some((piece, finished.data.freeze())), contribs)
        } else {
            (None, Vec::new())
        };

        self.refresh_endgame_flag();
        BlockOutcome {
            cancel_peers,
            completed_piece,
            completed_contributors,
        }
    }

    pub fn complete_verification(&mut self, piece: u32, valid: bool) {
        let idx = piece as usize;
        if idx >= self.meta.num_pieces() {
            return;
        }
        self.verifying[idx] = false;
        if valid {
            self.have.set(idx, true);
            self.active.remove(&piece);
        } else {
            self.active.remove(&piece);
        }
        self.refresh_endgame_flag();
    }

    /// Produce up to `max_buckets` summary states for visual piece map:
    /// 0 = missing, 1 = active/partial/verifying, 2 = complete, 3 = unwanted.
    pub fn piece_map_buckets(&self, max_buckets: usize) -> Vec<u8> {
        let total = self.meta.num_pieces();
        if total == 0 || max_buckets == 0 {
            return Vec::new();
        }
        let buckets = total.min(max_buckets);
        let mut out = Vec::with_capacity(buckets);
        for b in 0..buckets {
            let start = (b * total) / buckets;
            let end = (((b + 1) * total) / buckets).max(start + 1).min(total);
            let mut has_active = false;
            let mut has_missing = false;
            let mut has_complete = false;
            for idx in start..end {
                if !self.wanted.has(idx) {
                    continue;
                }
                if self.have.has(idx) {
                    has_complete = true;
                } else if self.verifying[idx] || self.active.contains_key(&(idx as u32)) {
                    has_active = true;
                } else {
                    has_missing = true;
                }
            }
            let code = if has_active {
                1
            } else if has_missing {
                0
            } else if has_complete {
                2
            } else {
                3
            };
            out.push(code);
        }
        out
    }

    fn refresh_endgame_flag(&mut self) {
        let mut remaining_pieces = 0usize;
        let mut unstarted_pieces = 0usize;
        for idx in 0..self.meta.num_pieces() {
            if self.wanted.has(idx) && !self.have.has(idx) {
                remaining_pieces += 1;
                if !self.verifying[idx] && !self.active.contains_key(&(idx as u32)) {
                    unstarted_pieces += 1;
                }
            }
        }
        if remaining_pieces == 0 {
            self.endgame = false;
            return;
        }
        let blocks_per_piece = self.meta.piece_length.div_ceil(BLOCK_SIZE) as usize;
        let approx_remaining_blocks = remaining_pieces * blocks_per_piece;
        self.endgame =
            remaining_pieces <= 8 || approx_remaining_blocks <= 256 || unstarted_pieces == 0;
    }
}
