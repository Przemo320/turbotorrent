use super::*;
use axum::{body::Body, http::HeaderMap};
fn range(header: Option<&str>, size: u64) -> Option<(u64, u64)> {
    if size == 0 {
        return None;
    }
    let Some(s) = header else {
        return Some((0, size - 1));
    };
    let (a, b) = s.strip_prefix("bytes=")?.split_once('-')?;
    if a.is_empty() {
        let tail = b.parse::<u64>().ok()?;
        return (tail > 0).then(|| (size.saturating_sub(tail), size - 1));
    }
    let start = a.parse::<u64>().ok()?;
    let end = if b.is_empty() {
        size - 1
    } else {
        b.parse::<u64>().ok()?.min(size - 1)
    };
    (start <= end).then_some((start, end))
}
fn mime(name: &str) -> Option<&'static str> {
    match name.rsplit('.').next()?.to_ascii_lowercase().as_str() {
        "mp4" | "m4v" => Some("video/mp4"),
        "mkv" => Some("video/x-matroska"),
        "webm" => Some("video/webm"),
        "mov" => Some("video/quicktime"),
        "avi" => Some("video/x-msvideo"),
        _ => None,
    }
}
pub(super) async fn serve(
    State(state): State<AppState>,
    Path((id, n)): Path<(String, usize)>,
    headers: HeaderMap,
) -> Response {
    response(state.engine, id, n, headers).await
}
async fn response(engine: TorrentEngine, id: String, n: usize, headers: HeaderMap) -> Response {
    let Ok(d) = engine.get_details(&id).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(file) = d.files.iter().find(|f| f.selected && f.index == n) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(kind) = mime(&file.path) else {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    };
    let size = file.length;
    let raw = headers.get(header::RANGE);
    let Some((start, end)) = range(raw.map(|v| v.to_str().unwrap_or("")), size) else {
        return (
            StatusCode::RANGE_NOT_SATISFIABLE,
            [(header::CONTENT_RANGE, format!("bytes */{size}"))],
        )
            .into_response();
    };
    let mut r = Response::builder()
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_TYPE, kind)
        .header(header::CACHE_CONTROL, "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .header(header::CONTENT_LENGTH, end - start + 1);
    if raw.is_some() {
        r = r
            .status(206)
            .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"))
    }
    let stream =
        futures::stream::try_unfold((engine, id, start), move |(engine, id, pos)| async move {
            if pos > end {
                return Ok::<_, std::io::Error>(None);
            }
            let chunk = tokio::time::timeout(std::time::Duration::from_secs(60), async {
                loop {
                    if let Some(b) = engine
                        .stream_chunk(&id, n, pos, (end - pos + 1).min(262144) as u32)
                        .await
                    {
                        break b;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                }
            })
            .await
            .map_err(std::io::Error::other)?;
            let next = pos + chunk.len() as u64;
            Ok(Some((chunk, (engine, id, next))))
        });
    r.body(Body::from_stream(stream)).unwrap()
}
pub async fn play(engine: TorrentEngine, id: String) -> Result<String, String> {
    let d = engine.get_details(&id).await.map_err(|e| e.to_string())?;
    let n = d
        .files
        .iter()
        .filter(|f| f.selected && mime(&f.path).is_some())
        .max_by_key(|f| f.length)
        .ok_or("Brak zaznaczonego filmu. Poczekaj na metadane.")?
        .index;
    let addr = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| e.to_string())?;
    let path = format!("/stream/{}", hex::encode(rand::random::<[u8; 24]>()));
    let url = format!(
        "http://127.0.0.1:{}{path}",
        addr.local_addr().unwrap().port()
    );
    engine
        .update_torrent_options(
            &id,
            UpdateTorrentOptions {
                sequential: Some(true),
                ..Default::default()
            },
        )
        .await
        .map_err(|e| e.to_string())?;
    let app = Router::new().route(&path, get(move |h: HeaderMap| response(engine, id, n, h)));
    let mut players = vec![PathBuf::from("vlc"), PathBuf::from("mpv")];
    if let Some(dir) = std::env::var_os("ProgramFiles") {
        players.insert(0, PathBuf::from(dir).join("VideoLAN/VLC/vlc.exe"))
    }
    for player in players {
        if std::process::Command::new(player).arg(&url).spawn().is_ok() {
            tokio::spawn(async move {
                let _ = axum::serve(addr, app)
                    .with_graceful_shutdown(tokio::time::sleep(std::time::Duration::from_secs(
                        21600,
                    )))
                    .await;
            });
            return Ok("Uruchomiono odtwarzacz • tryb sekwencyjny".into());
        }
    }
    Err("Nie znaleziono VLC lub mpv".into())
}
#[test]
fn ranges() {
    assert_eq!(range(Some("bytes=-3"), 10), Some((7, 9)));
    assert_eq!(range(Some("bytes=2-"), 10), Some((2, 9)));
    assert_eq!(range(Some("bytes=3-20"), 10), Some((3, 9)));
    assert_eq!(range(Some("bytes=10-"), 10), None);
    assert_eq!(range(Some("bytes=2-1"), 10), None);
}
