use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use reqwest::header::RANGE;
use reqwest::Client;
use tt_proto::TorrentMeta;

use crate::tracker::DiscoveryError;

/// BEP 19 HTTP/HTTPS WebSeed client supporting redirects and multi-file span assembly.
#[derive(Clone)]
pub struct WebSeedClient {
    http: Client,
    bound_http: Arc<Mutex<Option<(IpAddr, Client)>>>,
}

impl Default for WebSeedClient {
    fn default() -> Self {
        Self::new()
    }
}

impl WebSeedClient {
    pub fn new() -> Self {
        let http = Client::builder()
            .user_agent("TurboTorrent/1.0.0 (BEP-19 WebSeed)")
            .redirect(reqwest::redirect::Policy::limited(10))
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            http,
            bound_http: Arc::new(Mutex::new(None)),
        }
    }

    fn http_for_bind(&self, bind_ip: Option<IpAddr>) -> Result<Client, DiscoveryError> {
        let Some(ip) = bind_ip else {
            return Ok(self.http.clone());
        };
        if let Ok(guard) = self.bound_http.lock() {
            if let Some((cached_ip, ref client)) = *guard {
                if cached_ip == ip {
                    return Ok(client.clone());
                }
            }
        }
        let client = Client::builder()
            .user_agent("TurboTorrent/1.0.0 (BEP-19 WebSeed)")
            .local_address(ip)
            .redirect(reqwest::redirect::Policy::limited(10))
            .timeout(Duration::from_secs(20))
            .build()?;
        if let Ok(mut guard) = self.bound_http.lock() {
            *guard = Some((ip, client.clone()));
        }
        Ok(client)
    }

    /// Download a complete piece `[piece_index]` from `base_url` using HTTP Byte Ranges,
    /// transparently spanning multiple files if `meta.is_multi_file` is true.
    pub async fn fetch_piece(
        &self,
        base_url: &str,
        meta: &TorrentMeta,
        piece_index: u32,
    ) -> Result<Bytes, DiscoveryError> {
        self.fetch_piece_with_bind(base_url, meta, piece_index, None)
            .await
    }

    /// Variant of `fetch_piece` binding outbound HTTP sockets to `bind_ip` when set.
    pub async fn fetch_piece_with_bind(
        &self,
        base_url: &str,
        meta: &TorrentMeta,
        piece_index: u32,
        bind_ip: Option<IpAddr>,
    ) -> Result<Bytes, DiscoveryError> {
        let http = self.http_for_bind(bind_ip)?;
        let piece_len = meta.piece_size(piece_index) as u64;
        if piece_len == 0 {
            return Err(DiscoveryError::WebSeed("zero-length piece request".into()));
        }
        let global_start = (piece_index as u64) * (meta.piece_length as u64);
        let global_end = global_start + piece_len;

        if !meta.is_multi_file {
            let url = if base_url.ends_with('/') {
                format!("{base_url}{}", encode_url_path(&meta.name))
            } else {
                base_url.to_string()
            };
            return Self::fetch_range(&http, &url, global_start, global_end - 1, piece_len as usize)
                .await;
        }

        // Multi-file BEP 19: assemble ranges across every file overlapped by [global_start, global_end)
        let root = base_url.trim_end_matches('/');
        let mut assembled = BytesMut::with_capacity(piece_len as usize);

        for file in &meta.files {
            if file.length == 0 {
                continue;
            }
            let file_start = file.offset;
            let file_end = file.offset + file.length;
            if file_end <= global_start {
                continue;
            }
            if file_start >= global_end {
                break;
            }

            let seg_global_start = global_start.max(file_start);
            let seg_global_end = global_end.min(file_end);
            let in_file_start = seg_global_start - file_start;
            let in_file_end_inclusive = (seg_global_end - file_start) - 1;
            let expected = (seg_global_end - seg_global_start) as usize;

            let url = format!("{root}/{}", encode_url_path(&file.display_path));
            let chunk = Self::fetch_range(
                &http,
                &url,
                in_file_start,
                in_file_end_inclusive,
                expected,
            )
            .await?;
            assembled.extend_from_slice(&chunk);
        }

        if assembled.len() != piece_len as usize {
            return Err(DiscoveryError::WebSeed(format!(
                "assembled webseed piece size mismatch: got {}, expected {piece_len}",
                assembled.len()
            )));
        }
        Ok(assembled.freeze())
    }

    async fn fetch_range(
        http: &Client,
        url: &str,
        start: u64,
        end_inclusive: u64,
        expected_len: usize,
    ) -> Result<Bytes, DiscoveryError> {
        let range_hdr = format!("bytes={start}-{end_inclusive}");
        let resp = http
            .get(url)
            .header(RANGE, range_hdr)
            .send()
            .await?
            .error_for_status()?;
        let status = resp.status().as_u16();
        let body = resp.bytes().await?;

        if status == 206 {
            if body.len() != expected_len {
                return Err(DiscoveryError::WebSeed(format!(
                    "206 Partial Content length {} != expected {expected_len}",
                    body.len()
                )));
            }
            Ok(body)
        } else if status == 200 {
            // Server ignored Range and returned whole resource; slice safely if within bounds
            let end_excl = (end_inclusive + 1) as usize;
            let start_usize = start as usize;
            if body.len() >= end_excl && end_excl - start_usize == expected_len {
                Ok(body.slice(start_usize..end_excl))
            } else {
                Err(DiscoveryError::WebSeed(
                    "HTTP 200 response too short for requested range".into(),
                ))
            }
        } else {
            Err(DiscoveryError::WebSeed(format!(
                "unexpected HTTP status {status}"
            )))
        }
    }
}

fn encode_url_path(path: &str) -> String {
    path.split('/')
        .map(|seg| {
            let mut out = String::new();
            for b in seg.bytes() {
                if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                    out.push(b as char);
                } else {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
            out
        })
        .collect::<Vec<_>>()
        .join("/")
}
