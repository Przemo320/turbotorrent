use std::collections::{HashMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use bytes::{Bytes, BytesMut};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::{mpsc, oneshot};
use tt_proto::{BitField, TorrentMeta};

pub const DEFAULT_WRITE_CACHE_BYTES: usize = 128 * 1024 * 1024;
const MAX_COALESCE_BATCH: usize = 48;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("storage I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("piece index {0} out of range")]
    PieceOutOfRange(u32),
    #[error("invalid block range in piece {piece}: begin={begin}, len={len}")]
    InvalidBlockRange { piece: u32, begin: u32, len: u32 },
    #[error("piece {0} SHA-1 verification failed")]
    HashMismatch(u32),
    #[error("background disk writer stopped")]
    WriterClosed,
    #[error("worker join error: {0}")]
    Join(#[from] tokio::task::JoinError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSpan {
    pub file_index: usize,
    pub file_offset: u64,
    pub buf_offset: usize,
    pub len: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FastResumeData {
    pub info_hash_hex: String,
    pub total_length: u64,
    pub num_pieces: usize,
    pub bitfield_hex: String,
    pub uploaded_bytes: u64,
    pub file_lengths: Vec<u64>,
}

enum DiskJob {
    WritePiece { piece_index: u32, data: Bytes },
    Flush(oneshot::Sender<Result<(), StorageError>>),
}

struct BoundedPieceCache {
    entries: HashMap<u32, Bytes>,
    fifo: VecDeque<u32>,
    total_bytes: usize,
    max_bytes: usize,
}

impl BoundedPieceCache {
    fn new(max_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            fifo: VecDeque::new(),
            total_bytes: 0,
            max_bytes: max_bytes.max(1024 * 1024),
        }
    }

    fn insert(&mut self, piece: u32, data: Bytes) {
        let new_len = data.len();
        if let Some(prev) = self.entries.insert(piece, data) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.len());
            self.fifo.retain(|&p| p != piece);
        }
        self.total_bytes += new_len;
        self.fifo.push_back(piece);
        while self.total_bytes > self.max_bytes && self.entries.len() > 1 {
            if let Some(evict) = self.fifo.pop_front() {
                if let Some(old) = self.entries.remove(&evict) {
                    self.total_bytes = self.total_bytes.saturating_sub(old.len());
                }
            } else {
                break;
            }
        }
    }

    fn get(&self, piece: u32) -> Option<Bytes> {
        self.entries.get(&piece).cloned()
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.fifo.clear();
        self.total_bytes = 0;
    }

    fn set_max_bytes(&mut self, max_bytes: usize) {
        self.max_bytes = max_bytes.max(1024 * 1024);
        while self.total_bytes > self.max_bytes && self.entries.len() > 1 {
            if let Some(evict) = self.fifo.pop_front() {
                if let Some(old) = self.entries.remove(&evict) {
                    self.total_bytes = self.total_bytes.saturating_sub(old.len());
                }
            } else {
                break;
            }
        }
    }
}

struct FileHandlePool {
    abs_files: Arc<Vec<PathBuf>>,
    read_handles: Mutex<HashMap<usize, Arc<File>>>,
    write_handles: Mutex<HashMap<usize, Arc<File>>>,
}

impl FileHandlePool {
    fn new(abs_files: Arc<Vec<PathBuf>>) -> Self {
        Self {
            abs_files,
            read_handles: Mutex::new(HashMap::new()),
            write_handles: Mutex::new(HashMap::new()),
        }
    }

    fn get_read_handle(&self, file_idx: usize) -> io::Result<Arc<File>> {
        if let Ok(guard) = self.read_handles.lock() {
            if let Some(h) = guard.get(&file_idx) {
                return Ok(Arc::clone(h));
            }
        }
        if let Ok(guard) = self.write_handles.lock() {
            if let Some(h) = guard.get(&file_idx) {
                return Ok(Arc::clone(h));
            }
        }
        let path = &self.abs_files[file_idx];
        let opened = Arc::new(File::open(path)?);
        if let Ok(mut guard) = self.read_handles.lock() {
            guard.insert(file_idx, Arc::clone(&opened));
        }
        Ok(opened)
    }

    fn get_write_handle(&self, file_idx: usize) -> io::Result<Arc<File>> {
        if let Ok(guard) = self.write_handles.lock() {
            if let Some(h) = guard.get(&file_idx) {
                return Ok(Arc::clone(h));
            }
        }
        let path = &self.abs_files[file_idx];
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let opened = Arc::new(
            OpenOptions::new()
                .create(true)
                .read(true)
                .write(true)
                .truncate(false)
                .open(path)?,
        );
        if let Ok(mut guard) = self.write_handles.lock() {
            guard.insert(file_idx, Arc::clone(&opened));
        }
        Ok(opened)
    }

    fn clear(&self) {
        if let Ok(mut g) = self.read_handles.lock() {
            g.clear();
        }
        if let Ok(mut g) = self.write_handles.lock() {
            g.clear();
        }
    }
}

/// High-throughput multi-file torrent storage with pre-allocation, bounded RAM write-back cache,
/// write coalescing, pooled positional I/O, fast-resume metadata, and Rayon SHA-1/SHA-256 verification.
#[derive(Clone)]
pub struct TorrentStorage {
    meta: Arc<TorrentMeta>,
    download_dir: PathBuf,
    abs_files: Arc<Vec<PathBuf>>,
    handles: Arc<FileHandlePool>,
    cache: Arc<RwLock<BoundedPieceCache>>,
    queue_depth: Arc<AtomicUsize>,
    writer_tx: mpsc::Sender<DiskJob>,
    last_disk_error: Arc<RwLock<Option<String>>>,
}

/// Convert low-level OS / I/O errors into clear everyday Polish messages.
pub fn format_disk_error_pl(err: &std::io::Error) -> String {
    match err.kind() {
        std::io::ErrorKind::PermissionDenied => {
            "Brak uprawnień do zapisu w folderze docelowym. Sprawdź uprawnienia lub wybierz inny katalog.".to_string()
        }
        std::io::ErrorKind::NotFound => {
            "Folder docelowy lub dysk jest niedostępny.".to_string()
        }
        _ => match err.raw_os_error() {
            Some(5) => "Brak uprawnień do zapisu w folderze docelowym.".to_string(),
            Some(112) | Some(39) | Some(28) => {
                "Brak wolnego miejsca na dysku docelowym. Zwolnij miejsce i kliknij „Spróbuj ponownie”.".to_string()
            }
            _ => format!("Błąd zapisu na dysku: {err}"),
        },
    }
}

impl TorrentStorage {
    /// Open or create multi-file storage, restoring fast-resume state or running parallel
    /// `rayon` verification if existing files are present on disk.
    pub async fn open(
        meta: Arc<TorrentMeta>,
        download_dir: PathBuf,
        preallocate: bool,
    ) -> Result<(Self, BitField, u64), StorageError> {
        Self::open_with_cache(meta, download_dir, preallocate, DEFAULT_WRITE_CACHE_BYTES).await
    }

    /// Open or create multi-file storage with an explicit write-back RAM cache byte budget.
    pub async fn open_with_cache(
        meta: Arc<TorrentMeta>,
        download_dir: PathBuf,
        preallocate: bool,
        cache_bytes: usize,
    ) -> Result<(Self, BitField, u64), StorageError> {
        let abs_files: Vec<PathBuf> = meta
            .files
            .iter()
            .map(|f| download_dir.join(&f.path))
            .collect();
        let abs_files = Arc::new(abs_files);
        let handles = Arc::new(FileHandlePool::new(Arc::clone(&abs_files)));

        let meta_init = Arc::clone(&meta);
        let dir_init = download_dir.clone();
        let files_init = Arc::clone(&abs_files);
        let handles_init = Arc::clone(&handles);

        let (bitfield, uploaded_prev) = tokio::task::spawn_blocking(move || {
            init_files_and_resume(
                &meta_init,
                &dir_init,
                &files_init,
                &handles_init,
                preallocate,
            )
        })
        .await??;

        let cache = Arc::new(RwLock::new(BoundedPieceCache::new(cache_bytes)));
        let queue_depth = Arc::new(AtomicUsize::new(0));
        let last_disk_error: Arc<RwLock<Option<String>>> = Arc::new(RwLock::new(None));
        let (writer_tx, mut writer_rx) = mpsc::channel::<DiskJob>(512);

        let writer_meta = Arc::clone(&meta);
        let writer_handles = Arc::clone(&handles);
        let writer_qd = Arc::clone(&queue_depth);
        let writer_err = Arc::clone(&last_disk_error);

        tokio::spawn(async move {
            while let Some(job) = writer_rx.recv().await {
                let mut batch: Vec<(u32, Bytes)> = Vec::new();
                let mut pending_flush: Option<oneshot::Sender<Result<(), StorageError>>> = None;

                match job {
                    DiskJob::WritePiece { piece_index, data } => {
                        batch.push((piece_index, data));
                    }
                    DiskJob::Flush(reply) => {
                        pending_flush = Some(reply);
                    }
                }

                // Write Coalescing: drain up to MAX_COALESCE_BATCH queued pieces in one shot
                while batch.len() < MAX_COALESCE_BATCH && pending_flush.is_none() {
                    match writer_rx.try_recv() {
                        Ok(DiskJob::WritePiece { piece_index, data }) => {
                            batch.push((piece_index, data));
                        }
                        Ok(DiskJob::Flush(reply)) => {
                            pending_flush = Some(reply);
                            break;
                        }
                        Err(_) => break,
                    }
                }

                let mut batch_err: Option<StorageError> = None;
                if !batch.is_empty() {
                    let count = batch.len();
                    let m = Arc::clone(&writer_meta);
                    let hp = Arc::clone(&writer_handles);
                    let res = tokio::task::spawn_blocking(move || {
                        write_coalesced_batch_sync(&m, &hp, batch)
                    })
                    .await;
                    match res {
                        Err(e) => {
                            let msg = format!("Błąd wątku zapisu na dysk: {e}");
                            tracing::warn!("{msg}");
                            if let Ok(mut g) = writer_err.write() {
                                *g = Some(msg);
                            }
                            batch_err = Some(StorageError::Join(e));
                        }
                        Ok(Err(StorageError::Io(io_err))) => {
                            let msg = format_disk_error_pl(&io_err);
                            tracing::warn!("{msg}");
                            if let Ok(mut g) = writer_err.write() {
                                *g = Some(msg);
                            }
                            batch_err = Some(StorageError::Io(io_err));
                        }
                        Ok(Err(other)) => {
                            let msg = format!("Błąd zapisu na dysku: {other}");
                            tracing::warn!("{msg}");
                            if let Ok(mut g) = writer_err.write() {
                                *g = Some(msg);
                            }
                            batch_err = Some(other);
                        }
                        Ok(Ok(())) => {}
                    }
                    writer_qd.fetch_sub(count, Ordering::SeqCst);
                }

                if let Some(reply) = pending_flush {
                    if let Some(err) = batch_err {
                        let _ = reply.send(Err(err));
                    } else {
                        let _ = reply.send(Ok(()));
                    }
                }
            }
        });

        let storage = Self {
            meta,
            download_dir,
            abs_files,
            handles,
            cache,
            queue_depth,
            writer_tx,
            last_disk_error,
        };
        Ok((storage, bitfield, uploaded_prev))
    }

    pub fn set_cache_budget_bytes(&self, cache_bytes: usize) {
        if let Ok(mut guard) = self.cache.write() {
            guard.set_max_bytes(cache_bytes);
        }
    }

    /// Release cached OS file handles (required on Windows prior to moving or deleting files).
    pub fn close_handles(&self) {
        self.handles.clear();
    }

    pub fn take_disk_error(&self) -> Option<String> {
        self.last_disk_error.write().ok().and_then(|mut g| g.take())
    }

    pub fn report_disk_error(&self, msg: String) {
        if let Ok(mut g) = self.last_disk_error.write() {
            *g = Some(msg);
        }
    }

    /// Force full Rayon SHA-1 / SHA-256 verification of every piece currently on disk.
    pub async fn recheck_all(&self) -> Result<BitField, StorageError> {
        self.recheck_all_with_uploaded(0).await
    }

    /// Force full Rayon SHA-1 / SHA-256 verification while preserving `uploaded_bytes` in fast-resume.
    pub async fn recheck_all_with_uploaded(
        &self,
        uploaded_bytes: u64,
    ) -> Result<BitField, StorageError> {
        let _ = self.flush().await;
        if let Ok(mut guard) = self.cache.write() {
            guard.clear();
        }
        let meta = Arc::clone(&self.meta);
        let handles = Arc::clone(&self.handles);
        let bf =
            tokio::task::spawn_blocking(move || verify_all_pieces_sync(&meta, &handles)).await?;
        let _ = self.save_fast_resume(&bf, uploaded_bytes).await;
        Ok(bf)
    }

    /// Flush all buffered pieces, move torrent files and fast-resume data to `new_dir`,
    /// and return a reopened `TorrentStorage` bound to the new folder.
    pub async fn move_to_dir(
        &self,
        new_dir: PathBuf,
        preallocate: bool,
    ) -> Result<TorrentStorage, StorageError> {
        self.flush().await?;
        if let Ok(mut guard) = self.cache.write() {
            guard.clear();
        }
        self.close_handles();
        let meta = Arc::clone(&self.meta);
        let old_dir = self.download_dir.clone();
        let old_files = Arc::clone(&self.abs_files);
        let new_dir_clone = new_dir.clone();

        tokio::task::spawn_blocking(move || -> Result<(), StorageError> {
            fs::create_dir_all(&new_dir_clone)?;
            for (entry, src) in meta.files.iter().zip(old_files.iter()) {
                let dst = new_dir_clone.join(&entry.path);
                reject_links(&new_dir_clone, &dst)?;
                reject_links(&old_dir, src)?;
                if src != &dst && dst.try_exists()? {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "Destination file already exists",
                    )
                    .into());
                }
            }
            for (entry, src_path) in meta.files.iter().zip(old_files.iter()) {
                let dst_path = new_dir_clone.join(&entry.path);
                if let Some(parent) = dst_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                if src_path == &dst_path || !src_path.exists() {
                    continue;
                }
                if fs::rename(src_path, &dst_path).is_err() {
                    fs::copy(src_path, &dst_path)?;
                    let _ = fs::remove_file(src_path);
                }
            }
            // Move fast-resume file if present
            let old_res = resume_path(&old_dir, &meta.info_hash_hex());
            let new_res = resume_path(&new_dir_clone, &meta.info_hash_hex());
            if old_res.exists() && old_res != new_res {
                if let Some(parent) = new_res.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                if fs::rename(&old_res, &new_res).is_err() && fs::copy(&old_res, &new_res).is_ok() {
                    let _ = fs::remove_file(&old_res);
                }
            }
            // Remove empty source directory for multi-file torrent if cleanly vacated
            if meta.is_multi_file {
                let old_root = old_dir.join(&meta.name);
                if old_root.exists() && old_root != new_dir_clone.join(&meta.name) {
                    let _ = remove_empty_dirs(&old_root);
                }
            }
            Ok(())
        })
        .await??;

        let max_bytes = self
            .cache
            .read()
            .map(|g| g.max_bytes)
            .unwrap_or(DEFAULT_WRITE_CACHE_BYTES);
        let (moved_storage, _, _) = TorrentStorage::open_with_cache(
            Arc::clone(&self.meta),
            new_dir,
            preallocate,
            max_bytes,
        )
        .await?;
        Ok(moved_storage)
    }

    pub fn download_dir(&self) -> &Path {
        &self.download_dir
    }

    pub fn disk_queue_depth(&self) -> usize {
        self.queue_depth.load(Ordering::Relaxed)
    }

    /// Offload SHA-1 / BEP 52 SHA-256 verification to blocking pool; if valid, insert into
    /// write-back RAM cache immediately (zero-latency seeding) and enqueue async coalesced flush.
    pub async fn verify_and_store_piece(
        &self,
        piece_index: u32,
        data: Bytes,
    ) -> Result<(), StorageError> {
        let idx = piece_index as usize;
        if idx >= self.meta.num_pieces() {
            return Err(StorageError::PieceOutOfRange(piece_index));
        }
        let expected_len = self.meta.piece_size(piece_index) as usize;
        if data.len() != expected_len {
            return Err(StorageError::InvalidBlockRange {
                piece: piece_index,
                begin: 0,
                len: data.len() as u32,
            });
        }

        let meta_chk = Arc::clone(&self.meta);
        let data_for_hash = data.clone();
        let valid = tokio::task::spawn_blocking(move || {
            meta_chk.verify_piece_bytes(piece_index, &data_for_hash)
        })
        .await?;

        if !valid {
            return Err(StorageError::HashMismatch(piece_index));
        }

        if let Ok(mut guard) = self.cache.write() {
            guard.insert(piece_index, data.clone());
        }

        self.queue_depth.fetch_add(1, Ordering::SeqCst);
        if self
            .writer_tx
            .send(DiskJob::WritePiece { piece_index, data })
            .await
            .is_err()
        {
            self.queue_depth.fetch_sub(1, Ordering::SeqCst);
            return Err(StorageError::WriterClosed);
        }

        Ok(())
    }

    /// Read a block `(piece_index, begin, length)` for seeding or verification.
    /// Serves directly from the write-back RAM cache when hot, falling back to mmap/disk read.
    pub async fn read_block(
        &self,
        piece_index: u32,
        begin: u32,
        length: u32,
    ) -> Result<Bytes, StorageError> {
        let piece_len = self.meta.piece_size(piece_index);
        if piece_len == 0 {
            return Err(StorageError::PieceOutOfRange(piece_index));
        }
        let end = begin
            .checked_add(length)
            .ok_or(StorageError::InvalidBlockRange {
                piece: piece_index,
                begin,
                len: length,
            })?;
        if end > piece_len {
            return Err(StorageError::InvalidBlockRange {
                piece: piece_index,
                begin,
                len: length,
            });
        }

        if let Ok(guard) = self.cache.read() {
            if let Some(cached) = guard.get(piece_index) {
                return Ok(cached.slice((begin as usize)..(end as usize)));
            }
        }

        let meta = Arc::clone(&self.meta);
        let handles = Arc::clone(&self.handles);
        let global_offset = (piece_index as u64) * (self.meta.piece_length as u64) + (begin as u64);
        let len_usize = length as usize;

        tokio::task::spawn_blocking(move || {
            let mut out = BytesMut::zeroed(len_usize);
            read_range_sync(&meta, &handles, global_offset, &mut out)?;
            Ok(out.freeze())
        })
        .await?
    }

    /// Wait until all queued write-back pieces have been committed to disk.
    pub async fn flush(&self) -> Result<(), StorageError> {
        let (tx, rx) = oneshot::channel();
        self.writer_tx
            .send(DiskJob::Flush(tx))
            .await
            .map_err(|_| StorageError::WriterClosed)?;
        rx.await.map_err(|_| StorageError::WriterClosed)?
    }

    /// Persist fast-resume state to `.tt_resume/<info_hash>.json`.
    pub async fn save_fast_resume(
        &self,
        bitfield: &BitField,
        uploaded_bytes: u64,
    ) -> Result<(), StorageError> {
        let resume = FastResumeData {
            info_hash_hex: self.meta.info_hash_hex(),
            total_length: self.meta.total_length,
            num_pieces: self.meta.num_pieces(),
            bitfield_hex: hex::encode(bitfield.as_bytes()),
            uploaded_bytes,
            file_lengths: self.meta.files.iter().map(|f| f.length).collect(),
        };
        let dir = self.download_dir.clone();
        tokio::task::spawn_blocking(move || write_resume_file(&dir, &resume)).await?
    }

    /// Remove `.tt_resume/<info_hash>.json` when deleting a torrent's data.
    pub async fn remove_resume_file(&self) {
        let path = resume_path(&self.download_dir, &self.meta.info_hash_hex());
        let _ = tokio::fs::remove_file(path).await;
    }

    /// Compute downloaded byte count per file from the current piece `BitField`.
    pub fn per_file_downloaded(&self, bitfield: &BitField) -> Vec<u64> {
        let mut counts = vec![0u64; self.meta.files.len()];
        let piece_len = self.meta.piece_length as u64;

        for piece_idx in 0..self.meta.num_pieces() {
            if !bitfield.has(piece_idx) {
                continue;
            }
            let p_start = (piece_idx as u64) * piece_len;
            let p_end = p_start + (self.meta.piece_size(piece_idx as u32) as u64);
            let spans = compute_file_spans(&self.meta, p_start, (p_end - p_start) as usize);
            for span in spans {
                counts[span.file_index] += span.len as u64;
            }
        }
        counts
    }
}

/// Compute exact multi-file byte spans for any `[global_offset, global_offset + len)` window.
pub fn compute_file_spans(meta: &TorrentMeta, global_offset: u64, len: usize) -> Vec<FileSpan> {
    if len == 0 {
        return Vec::new();
    }
    let end_offset = global_offset + (len as u64);
    let mut spans = Vec::new();
    let mut buf_cursor = 0usize;

    let start_idx = meta
        .files
        .partition_point(|f| f.offset + f.length <= global_offset);

    for (rel_idx, f) in meta.files[start_idx..].iter().enumerate() {
        let idx = start_idx + rel_idx;
        if f.length == 0 {
            continue;
        }
        let f_start = f.offset;
        let f_end = f.offset + f.length;
        if f_start >= end_offset {
            break;
        }

        let seg_start = global_offset.max(f_start);
        let seg_end = end_offset.min(f_end);
        let seg_len = (seg_end - seg_start) as usize;

        spans.push(FileSpan {
            file_index: idx,
            file_offset: seg_start - f_start,
            buf_offset: buf_cursor,
            len: seg_len,
        });
        buf_cursor += seg_len;
    }

    spans
}

/// Sort queued pieces and coalesce contiguous runs into single multi-megabyte sequential writes.
fn write_coalesced_batch_sync(
    meta: &TorrentMeta,
    handles: &FileHandlePool,
    mut batch: Vec<(u32, Bytes)>,
) -> Result<(), StorageError> {
    batch.sort_unstable_by_key(|(idx, _)| *idx);

    let mut i = 0;
    while i < batch.len() {
        let start_piece = batch[i].0;
        let global_offset = (start_piece as u64) * (meta.piece_length as u64);

        let mut j = i + 1;
        while j < batch.len()
            && batch[j].0 == batch[j - 1].0 + 1
            && batch[j - 1].1.len() == meta.piece_length as usize
        {
            j += 1;
        }

        if j == i + 1 {
            write_range_sync(meta, handles, global_offset, &batch[i].1)?;
        } else {
            let total_len: usize = batch[i..j].iter().map(|(_, b)| b.len()).sum();
            let mut merged = Vec::with_capacity(total_len);
            for (_, b) in &batch[i..j] {
                merged.extend_from_slice(b);
            }
            write_range_sync(meta, handles, global_offset, &merged)?;
        }
        i = j;
    }

    Ok(())
}

#[cfg(windows)]
fn file_write_at(file: &File, offset: u64, mut slice: &[u8]) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    let mut pos = offset;
    while !slice.is_empty() {
        let written = file.seek_write(slice, pos)?;
        if written == 0 {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "failed to write whole buffer to file",
            ));
        }
        pos += written as u64;
        slice = &slice[written..];
    }
    Ok(())
}

#[cfg(not(windows))]
fn file_write_at(file: &File, offset: u64, slice: &[u8]) -> io::Result<()> {
    use std::os::unix::fs::FileExt;
    file.write_all_at(slice, offset)
}

#[cfg(windows)]
fn file_read_at(file: &File, offset: u64, mut out: &mut [u8]) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    let mut pos = offset;
    while !out.is_empty() {
        let n = file.seek_read(out, pos)?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "unexpected EOF while reading file range",
            ));
        }
        pos += n as u64;
        out = &mut out[n..];
    }
    Ok(())
}

#[cfg(not(windows))]
fn file_read_at(file: &File, offset: u64, out: &mut [u8]) -> io::Result<()> {
    use std::os::unix::fs::FileExt;
    file.read_exact_at(out, offset)
}

fn write_range_sync(
    meta: &TorrentMeta,
    handles: &FileHandlePool,
    global_offset: u64,
    data: &[u8],
) -> Result<(), StorageError> {
    let spans = compute_file_spans(meta, global_offset, data.len());
    for span in spans {
        if span.len == 0 {
            continue;
        }
        let file = handles.get_write_handle(span.file_index)?;
        let slice = &data[span.buf_offset..span.buf_offset + span.len];
        file_write_at(&file, span.file_offset, slice)?;
    }
    Ok(())
}

fn read_range_sync(
    meta: &TorrentMeta,
    handles: &FileHandlePool,
    global_offset: u64,
    out: &mut [u8],
) -> Result<(), StorageError> {
    let spans = compute_file_spans(meta, global_offset, out.len());
    for span in spans {
        if span.len == 0 {
            continue;
        }
        let file = handles.get_read_handle(span.file_index)?;
        file_read_at(
            &file,
            span.file_offset,
            &mut out[span.buf_offset..span.buf_offset + span.len],
        )?;
    }
    Ok(())
}

fn reject_links(root: &Path, path: &Path) -> io::Result<()> {
    let mut current = root.to_path_buf();
    for segment in path
        .strip_prefix(root)
        .map_err(io::Error::other)?
        .components()
    {
        if !matches!(segment, std::path::Component::Normal(_)) {
            return Err(io::Error::other("invalid torrent path"));
        }
        current.push(segment);
        let md = match fs::symlink_metadata(&current) {
            Ok(md) => md,
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(e) => return Err(e),
        };
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if md.file_attributes() & 0x400 != 0 {
                return Err(io::Error::other("reparse point"));
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if md.is_file() && md.nlink() > 1 {
                return Err(io::Error::other("hard link"));
            }
        }
        if md.is_symlink() {
            return Err(io::Error::other("symbolic link"));
        }
    }
    Ok(())
}
fn init_files_and_resume(
    meta: &TorrentMeta,
    download_dir: &Path,
    abs_files: &[PathBuf],
    handles: &FileHandlePool,
    preallocate: bool,
) -> Result<(BitField, u64), StorageError> {
    fs::create_dir_all(download_dir)?;
    for path in abs_files {
        reject_links(download_dir, path)?;
    }

    let mut all_existing_match_size = true;
    let mut any_non_empty_exists = false;
    for (entry, path) in meta.files.iter().zip(abs_files.iter()) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        match fs::metadata(path) {
            Ok(md) => {
                if md.len() > 0 {
                    any_non_empty_exists = true;
                }
                if md.len() != entry.length {
                    all_existing_match_size = false;
                    if preallocate {
                        let f = OpenOptions::new()
                            .create(true)
                            .write(true)
                            .truncate(false)
                            .open(path)?;
                        f.set_len(entry.length)?;
                    }
                }
            }
            Err(_) => {
                all_existing_match_size = false;
                if preallocate {
                    let f = OpenOptions::new()
                        .create(true)
                        .write(true)
                        .truncate(false)
                        .open(path)?;
                    if entry.length > 0 {
                        f.set_len(entry.length)?;
                    }
                }
            }
        }
    }

    if let Some(resume) = read_resume_file(download_dir, &meta.info_hash_hex()) {
        if resume.total_length == meta.total_length && resume.num_pieces == meta.num_pieces() {
            if let Ok(raw_bf) = hex::decode(&resume.bitfield_hex) {
                let bf = BitField::from_wire(&raw_bf, meta.num_pieces());
                if all_existing_match_size || resume_bitfield_files_plausible(meta, abs_files, &bf)
                {
                    return Ok((bf, resume.uploaded_bytes));
                }
            }
        }
    }

    if all_existing_match_size || any_non_empty_exists {
        // Parallel Rayon verification across all pieces present on disk
        let bf = verify_all_pieces_sync(meta, handles);
        return Ok((bf, 0));
    }

    Ok((BitField::new_empty(meta.num_pieces()), 0))
}

fn resume_bitfield_files_plausible(
    meta: &TorrentMeta,
    abs_files: &[PathBuf],
    bf: &BitField,
) -> bool {
    let piece_len = meta.piece_length as u64;
    let mut required_end = vec![0u64; meta.files.len()];
    for piece_idx in 0..meta.num_pieces() {
        if !bf.has(piece_idx) {
            continue;
        }
        let g_start = (piece_idx as u64) * piece_len;
        let p_size = meta.piece_size(piece_idx as u32) as usize;
        for span in compute_file_spans(meta, g_start, p_size) {
            let end = span.file_offset + span.len as u64;
            if end > required_end[span.file_index] {
                required_end[span.file_index] = end;
            }
        }
    }
    for (idx, &needed) in required_end.iter().enumerate() {
        if needed == 0 {
            continue;
        }
        let Ok(md) = fs::metadata(&abs_files[idx]) else {
            return false;
        };
        if md.len() < needed {
            return false;
        }
    }
    true
}

fn verify_all_pieces_sync(meta: &TorrentMeta, handles: &FileHandlePool) -> BitField {
    let verified_indices: Vec<usize> = (0..meta.num_pieces())
        .into_par_iter()
        .filter(|&piece_idx| {
            let p_size = meta.piece_size(piece_idx as u32) as usize;
            if p_size == 0 {
                return false;
            }
            let mut buf = vec![0u8; p_size];
            let g_off = (piece_idx as u64) * (meta.piece_length as u64);
            if read_range_sync(meta, handles, g_off, &mut buf).is_ok() {
                meta.verify_piece_bytes(piece_idx as u32, &buf)
            } else {
                false
            }
        })
        .collect();

    let mut bf = BitField::new_empty(meta.num_pieces());
    for idx in verified_indices {
        bf.set(idx, true);
    }
    bf
}

fn remove_empty_dirs(dir: &Path) -> std::io::Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let p = entry?.path();
        if p.is_dir() {
            let _ = remove_empty_dirs(&p);
        }
    }
    fs::remove_dir(dir)
}

fn resume_path(download_dir: &Path, info_hash_hex: &str) -> PathBuf {
    download_dir
        .join(".tt_resume")
        .join(format!("{info_hash_hex}.json"))
}

fn write_resume_file(download_dir: &Path, data: &FastResumeData) -> Result<(), StorageError> {
    let path = resume_path(download_dir, &data.info_hash_hex);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_vec_pretty(data).unwrap_or_default();
    fs::write(path, json)?;
    Ok(())
}

fn read_resume_file(download_dir: &Path, info_hash_hex: &str) -> Option<FastResumeData> {
    let path = resume_path(download_dir, info_hash_hex);
    let raw = fs::read(path).ok()?;
    serde_json::from_slice(&raw).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[tokio::test]
    async fn test_multifile_boundary_write_corrupt_reject_and_resume() {
        let file_a = vec![0xAAu8; 10_000];
        let file_b = vec![0xBBu8; 15_000];
        let file_c = vec![0xCCu8; 12_000];
        let mut concat = Vec::new();
        concat.extend_from_slice(&file_a);
        concat.extend_from_slice(&file_b);
        concat.extend_from_slice(&file_c);

        let torrent_raw = TorrentMeta::build_torrent_bytes(
            "multi_boundary_pkg",
            16384,
            &[
                (&["part1.bin"], &file_a),
                (&["sub", "part2.bin"], &file_b),
                (&["sub", "part3.bin"], &file_c),
            ],
            &[],
            &[],
        );
        let meta = Arc::new(TorrentMeta::from_torrent_bytes(&torrent_raw).unwrap());
        assert_eq!(meta.num_pieces(), 3);

        let tmp_dir = env::temp_dir().join(format!(
            "tt_storage_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));

        let (storage, mut bf, _) = TorrentStorage::open(Arc::clone(&meta), tmp_dir.clone(), true)
            .await
            .unwrap();
        assert_eq!(bf.count_ones(), 0);

        let bad_piece = Bytes::from(vec![0xFFu8; 16384]);
        let err = storage.verify_and_store_piece(0, bad_piece).await;
        assert!(matches!(err, Err(StorageError::HashMismatch(0))));

        for idx in 0..3u32 {
            let start = (idx as usize) * 16384;
            let end = (start + (meta.piece_size(idx) as usize)).min(concat.len());
            let piece_bytes = Bytes::copy_from_slice(&concat[start..end]);
            storage
                .verify_and_store_piece(idx, piece_bytes)
                .await
                .unwrap();
            bf.set(idx as usize, true);
        }

        storage.flush().await.unwrap();
        storage.save_fast_resume(&bf, 123_456).await.unwrap();

        let blk = storage.read_block(0, 9_500, 1_500).await.unwrap();
        assert_eq!(&blk[..500], &file_a[9_500..10_000]);
        assert_eq!(&blk[500..], &file_b[0..1_000]);

        let (st2, resumed_bf, resumed_up) =
            TorrentStorage::open(Arc::clone(&meta), tmp_dir.clone(), true)
                .await
                .unwrap();
        assert!(resumed_bf.is_complete());
        assert_eq!(resumed_up, 123_456);
        st2.close_handles();
        storage.close_handles();
        drop(st2);
        drop(storage);

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_non_preallocated_partial_resume_and_bounded_cache() {
        let mut cache = BoundedPieceCache::new(2 * 1024 * 1024);
        let big = Bytes::from(vec![0x11u8; 1024 * 1024]);
        cache.insert(0, big.clone());
        cache.insert(1, big.clone());
        cache.insert(2, big.clone());
        assert!(cache.total_bytes <= 2 * 1024 * 1024);
        assert!(cache.get(0).is_none());
        assert!(cache.get(2).is_some());

        let f1 = vec![0xAAu8; 16_384];
        let f2 = vec![0xBBu8; 16_384];
        let torrent_raw = TorrentMeta::build_torrent_bytes(
            "sparse_resume",
            16_384,
            &[(&["a.bin"], &f1), (&["b.bin"], &f2)],
            &[],
            &[],
        );
        let meta = Arc::new(TorrentMeta::from_torrent_bytes(&torrent_raw).unwrap());
        let tmp_dir = env::temp_dir().join(format!(
            "tt_sparse_resume_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));

        let (storage, bf0, _) =
            TorrentStorage::open_with_cache(Arc::clone(&meta), tmp_dir.clone(), false, 1024 * 1024)
                .await
                .unwrap();
        assert_eq!(bf0.count_ones(), 0);
        storage
            .verify_and_store_piece(0, Bytes::copy_from_slice(&f1))
            .await
            .unwrap();
        storage.flush().await.unwrap();
        storage.close_handles();
        drop(storage);

        // Even without fast-resume and with b.bin missing, reopening with preallocate=false
        // must verify and preserve piece 0!
        let (st2, bf1, _) =
            TorrentStorage::open_with_cache(Arc::clone(&meta), tmp_dir.clone(), false, 1024 * 1024)
                .await
                .unwrap();
        assert!(bf1.has(0));
        assert!(!bf1.has(1));

        let bf_recheck = st2.recheck_all_with_uploaded(55_555).await.unwrap();
        assert!(bf_recheck.has(0));
        st2.close_handles();
        drop(st2);

        let (st3, bf2, up2) =
            TorrentStorage::open_with_cache(Arc::clone(&meta), tmp_dir.clone(), false, 1024 * 1024)
                .await
                .unwrap();
        assert!(bf2.has(0));
        assert_eq!(up2, 55_555);
        st3.close_handles();
        drop(st3);
        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_coalesced_batch_and_mmap_readback() {
        let data = vec![0x77u8; 40_000];
        let torrent_raw =
            TorrentMeta::build_torrent_bytes("coalesce_demo.bin", 16384, &[(&[], &data)], &[], &[]);
        let meta = Arc::new(TorrentMeta::from_torrent_bytes(&torrent_raw).unwrap());
        let tmp_dir = env::temp_dir().join(format!(
            "tt_coalesce_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let abs_files = Arc::new(vec![tmp_dir.join("coalesce_demo.bin")]);
        let handles = FileHandlePool::new(Arc::clone(&abs_files));
        let _ = init_files_and_resume(&meta, &tmp_dir, &abs_files, &handles, true).unwrap();

        let batch = vec![
            (2u32, Bytes::copy_from_slice(&data[32_768..40_000])),
            (0u32, Bytes::copy_from_slice(&data[0..16_384])),
            (1u32, Bytes::copy_from_slice(&data[16_384..32_768])),
        ];
        write_coalesced_batch_sync(&meta, &handles, batch).unwrap();

        let mut out = vec![0u8; 40_000];
        read_range_sync(&meta, &handles, 0, &mut out).unwrap();
        assert_eq!(out, data);
        handles.clear();
        let _ = fs::remove_dir_all(&tmp_dir);
    }
}
