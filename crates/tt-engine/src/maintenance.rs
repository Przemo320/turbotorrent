use super::*;
use std::{
    fs,
    io::{self, Write},
    path::Path,
};
pub(super) fn atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let parent = path.parent().unwrap_or(Path::new("."));
    let mut f = tempfile::NamedTempFile::new_in(parent)?;
    f.write_all(data)?;
    f.as_file().sync_all()?;
    f.persist(path).map_err(|e| e.error)?;
    #[cfg(unix)]
    fs::File::open(parent)?.sync_all()?;
    Ok(())
}
pub(super) fn save(path: &Path, list: &[PersistedSession]) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(list)?;
    let backup = path.with_extension("json.bak");
    let old = fs::read(path)
        .ok()
        .filter(|v| serde_json::from_slice::<Vec<PersistedSession>>(v).is_ok());
    if let Some(data) = old {
        atomic(&backup, &data)?
    } else if !backup.exists() {
        atomic(&backup, &bytes)?
    }
    atomic(path, &bytes)
}
pub(super) fn load(path: &Path) -> Option<Vec<PersistedSession>> {
    [path.to_owned(), path.with_extension("json.bak")]
        .iter()
        .find_map(|p| serde_json::from_slice(&fs::read(p).ok()?).ok())
}
pub(super) fn check_disk(
    dir: &Path,
    meta: Option<&TorrentMeta>,
    cfg: &EngineConfig,
) -> Result<(), EngineError> {
    let free = fs2::available_space(dir)?;
    let need = meta.map_or(0, |m| {
        m.files.iter().fold(0u64, |sum, f| {
            sum.saturating_add(
                f.length
                    .saturating_sub(fs::metadata(dir.join(&f.path)).map_or(0, |x| x.len())),
            )
        })
    });
    let reserve = cfg.reserve_mib.saturating_mul(1 << 20);
    if free < reserve.saturating_add(if cfg.preallocate_files { need } else { 0 }) {
        return Err(EngineError::InvalidRequest(format!(
            "Za mało miejsca w {}. Wolne {} MiB, rezerwa {} MiB",
            dir.display(),
            free >> 20,
            cfg.reserve_mib
        )));
    }
    Ok(())
}
#[cfg(not(windows))]
pub(super) fn fullscreen() -> bool {
    false
}
#[cfg(windows)]
pub(super) fn fullscreen() -> bool {
    #[repr(C)]
    #[derive(Default, PartialEq)]
    struct Rect(i32, i32, i32, i32);
    #[repr(C)]
    struct Info {
        size: u32,
        monitor: Rect,
        work: Rect,
        flags: u32,
    }
    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> isize;
        fn GetShellWindow() -> isize;
        fn GetWindowRect(w: isize, r: *mut Rect) -> i32;
        fn MonitorFromWindow(w: isize, flag: u32) -> isize;
        fn GetMonitorInfoW(m: isize, i: *mut Info) -> i32;
        fn GetWindowThreadProcessId(w: isize, p: *mut u32) -> u32;
    }
    unsafe {
        let w = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(w, &mut pid);
        if w == 0 || w == GetShellWindow() || pid == std::process::id() {
            return false;
        }
        let mut r = Rect::default();
        let mut i = Info {
            size: std::mem::size_of::<Info>() as u32,
            monitor: Rect::default(),
            work: Rect::default(),
            flags: 0,
        };
        GetWindowRect(w, &mut r) != 0
            && GetMonitorInfoW(MonitorFromWindow(w, 2), &mut i) != 0
            && i.monitor == r
    }
}

impl TorrentEngine {
    pub(super) fn spawn_housekeeping(&self) {
        let e = self.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(2));
            let mut seen = HashMap::new();
            loop {
                interval.tick().await;
                if e.inner.stopped.load(AtomicOrdering::Acquire) {
                    break;
                }
                let cfg = e.get_config().await;
                for t in e.list_torrents().await {
                    if matches!(
                        t.state,
                        TorrentState::Downloading | TorrentState::FetchingMetadata
                    ) {
                        if let Err(error) = check_disk(Path::new(&t.download_dir), None, &cfg) {
                            logs::push_log("WARN", "disk", error.to_string());
                            let _ = e.pause_torrent(&t.id).await;
                        }
                    }
                }
                e.process_incomplete_moves().await;
                if cfg.watch_folder.trim().is_empty() {
                    continue;
                }
                let dir = PathBuf::from(&cfg.watch_folder);
                let Ok(mut rd) = tokio::fs::read_dir(&dir).await else {
                    continue;
                };
                let mut present = HashSet::new();
                while let Ok(Some(entry)) = rd.next_entry().await {
                    let path = entry.path();
                    if !path
                        .extension()
                        .is_some_and(|x| x.eq_ignore_ascii_case("torrent"))
                    {
                        continue;
                    }
                    let Ok(md) = entry.metadata().await else {
                        continue;
                    };
                    if !md.is_file() || md.len() > 32 * 1024 * 1024 {
                        continue;
                    }
                    let stamp = (md.len(), md.modified().ok());
                    present.insert(path.clone());
                    let prev = seen.entry(path.clone()).or_insert((stamp, false, false));
                    if prev.0 != stamp {
                        *prev = (stamp, false, false);
                    }
                    if !prev.1 {
                        prev.1 = true;
                        continue;
                    }
                    if prev.2 {
                        continue;
                    }
                    let req = AddTorrentRequest {
                        torrent_path: Some(path.to_string_lossy().into_owned()),
                        ..Default::default()
                    };
                    match e.add_torrent(req).await {
                        Ok(_) | Err(EngineError::AlreadyExists(_)) => {
                            prev.2 = true;
                            if cfg.watch_archive {
                                let archive = dir.join("przetworzone");
                                let dst = archive.join(entry.file_name());
                                if tokio::fs::create_dir_all(archive).await.is_ok()
                                    && tokio::fs::hard_link(&path, &dst).await.is_ok()
                                {
                                    let _ = tokio::fs::remove_file(path).await;
                                }
                            }
                        }
                        Err(err) => {
                            prev.2 = true;
                            logs::push_log("WARN", "watch", err.to_string());
                        }
                    }
                }
                seen.retain(|p, _| present.contains(p));
            }
        });
        let e = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(300)).await;
                if e.inner.stopped.load(AtomicOrdering::Acquire) {
                    break;
                }
                if !e.inner.killswitch_active.load(AtomicOrdering::Acquire)
                    && !e.inner.rss.get_state().await.feeds.is_empty()
                {
                    e.refresh_rss().await;
                }
            }
        });
    }
    pub async fn stream_chunk(
        &self,
        id: &str,
        index: usize,
        start: u64,
        limit: u32,
    ) -> Option<bytes::Bytes> {
        let handle = self.find_handle(id).await.ok()?;
        let (tx, rx) = oneshot::channel();
        handle
            .send(SessionCommand::ReadMedia(
                index,
                start,
                limit.min(262144),
                tx,
            ))
            .await;
        rx.await.ok().flatten()
    }
}
#[test]
fn backup_survives_torn_write() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("sessions.json");
    save(&p, &[]).unwrap();
    fs::write(&p, b"[").unwrap();
    assert_eq!(load(&p).unwrap().len(), 0);
}
