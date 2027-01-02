use super::*;
impl TorrentEngine {
    pub async fn check_update(
        &self,
        req: UpdateCheckRequest,
    ) -> Result<UpdateCheckResponse, EngineError> {
        let cfg = self.inner.config.read().await.clone();
        let url = req
            .url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                let c = cfg.update_check_url.trim();
                (!c.is_empty()).then_some(c)
            })
            .unwrap_or("https://api.github.com/repos/Przemo320/turbotorrent/releases/latest")
            .to_string();
        let current_version = req
            .current_version
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "1.0.0".to_string());

        let (bound_ip, ks) = evaluate_interface_binding(&cfg.bind_interface);
        let json_val: serde_json::Value = if url.starts_with("http://")
            || url.starts_with("https://")
        {
            let client = build_http_client(&url, bound_ip, ks, Duration::from_secs(10))?;
            let bytes = client
                .get(&url)
                .header("User-Agent", format!("TurboTorrent/{current_version}"))
                .header("Accept", "application/vnd.github+json")
                .send()
                .await
                .map_err(|e| EngineError::InvalidRequest(e.to_string()))?
                .error_for_status()
                .map_err(|e| EngineError::InvalidRequest(e.to_string()))?
                .bytes()
                .await
                .map_err(|e| EngineError::InvalidRequest(e.to_string()))?;
            serde_json::from_slice(&bytes)
                .map_err(|e| EngineError::InvalidRequest(e.to_string()))?
        } else {
            let raw = tokio::fs::read_to_string(&url).await?;
            serde_json::from_str(&raw).map_err(|e| EngineError::InvalidRequest(e.to_string()))?
        };

        let latest_version = json_val
            .get("version")
            .or_else(|| json_val.get("tag_name"))
            .or_else(|| json_val.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or(&current_version)
            .trim()
            .to_string();
        let download_url = json_val
            .get("download_url")
            .or_else(|| json_val.get("html_url"))
            .or_else(|| json_val.get("url"))
            .and_then(|v| v.as_str())
            .unwrap_or("https://github.com/Przemo320/turbotorrent/releases")
            .trim()
            .to_string();
        let release_notes = json_val
            .get("notes")
            .or_else(|| json_val.get("release_notes"))
            .or_else(|| json_val.get("body"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .chars()
            .take(1200)
            .collect::<String>();

        let (asset_name, asset_url, asset_size, sha256_url) = pick_release_assets(&json_val);
        let update_available = is_newer_version(&current_version, &latest_version);

        Ok(UpdateCheckResponse {
            current_version,
            latest_version,
            update_available,
            download_url,
            release_notes,
            checked_url: url,
            asset_name,
            asset_url,
            asset_size,
            sha256_url,
        })
    }

    pub async fn download_update_asset<F>(
        &self,
        info: &UpdateCheckResponse,
        on_progress: F,
    ) -> Result<PathBuf, EngineError>
    where
        F: Fn(u64, u64) + Send + Sync + 'static,
    {
        use tokio::io::AsyncWriteExt;

        let url = info.asset_url.as_deref().ok_or_else(|| {
            EngineError::InvalidRequest(
                "To wydanie nie zawiera paczki TurboTorrent-Portable-*.exe.".into(),
            )
        })?;
        let name = info
            .asset_name
            .as_deref()
            .ok_or_else(|| EngineError::InvalidRequest("Brak nazwy pliku aktualizacji.".into()))?;
        if !is_allowed_update_download_url(url) {
            return Err(EngineError::InvalidRequest(
                "Niedozwolony adres pobierania aktualizacji.".into(),
            ));
        }

        let cfg = self.inner.config.read().await.clone();
        let (bound_ip, ks) = evaluate_interface_binding(&cfg.bind_interface);
        let client = build_http_client(url, bound_ip, ks, Duration::from_secs(300))?;

        let tmp_dir = tempfile::tempdir()?.keep();
        let dest = tmp_dir.join(name);

        let mut resp = client
            .get(url)
            .header(
                "User-Agent",
                format!("TurboTorrent/{}", info.current_version),
            )
            .send()
            .await
            .map_err(|e| EngineError::InvalidRequest(e.to_string()))?
            .error_for_status()
            .map_err(|e| EngineError::InvalidRequest(e.to_string()))?;

        let total = resp.content_length().unwrap_or(info.asset_size);
        on_progress(0, total);

        let mut file = tokio::fs::File::create(&dest).await?;
        let mut downloaded = 0u64;
        let mut last_reported = 0u64;
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| EngineError::InvalidRequest(e.to_string()))?
        {
            file.write_all(&chunk).await?;
            downloaded += chunk.len() as u64;
            if downloaded - last_reported >= 64 * 1024 || (total > 0 && downloaded >= total) {
                on_progress(downloaded, total);
                last_reported = downloaded;
            }
        }
        file.flush().await?;
        drop(file);

        if downloaded == 0 {
            let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
            return Err(EngineError::InvalidRequest(
                "Pobrany plik aktualizacji jest pusty.".into(),
            ));
        }
        if info.asset_size > 0 && downloaded != info.asset_size {
            let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
            return Err(EngineError::InvalidRequest(format!(
                "Rozmiar pobranego pliku nie zgadza się ({downloaded} B zamiast {} B).",
                info.asset_size
            )));
        }
        on_progress(downloaded, downloaded.max(total));
        Ok(dest)
    }

    pub async fn verify_update_sha256(
        &self,
        info: &UpdateCheckResponse,
        portable_exe: &std::path::Path,
    ) -> Result<(), EngineError> {
        verify_pe_magic(portable_exe).map_err(EngineError::InvalidRequest)?;

        let sha_url = info.sha256_url.as_deref().ok_or_else(|| {
            EngineError::InvalidRequest(
                "To wydanie nie zawiera pliku SHA256SUMS.txt — przerwano aktualizację ze względów bezpieczeństwa."
                    .into(),
            )
        })?;
        let name = info.asset_name.as_deref().ok_or_else(|| {
            EngineError::InvalidRequest("Brak nazwy pliku aktualizacji.".into())
        })?;
        if !is_allowed_update_download_url(sha_url) {
            return Err(EngineError::InvalidRequest(
                "Niedozwolony adres pliku SHA256SUMS.txt.".into(),
            ));
        }

        let cfg = self.inner.config.read().await.clone();
        let (bound_ip, ks) = evaluate_interface_binding(&cfg.bind_interface);
        let client = build_http_client(sha_url, bound_ip, ks, Duration::from_secs(15))?;
        let text = client
            .get(sha_url)
            .header(
                "User-Agent",
                format!("TurboTorrent/{}", info.current_version),
            )
            .send()
            .await
            .map_err(|_| {
                EngineError::InvalidRequest(
                    "Nie udało się pobrać pliku SHA256SUMS.txt — przerwano aktualizację.".into(),
                )
            })?
            .error_for_status()
            .map_err(|_| {
                EngineError::InvalidRequest(
                    "Nie udało się pobrać pliku SHA256SUMS.txt — przerwano aktualizację.".into(),
                )
            })?
            .text()
            .await
            .map_err(|_| {
                EngineError::InvalidRequest(
                    "Nie udało się odczytać pliku SHA256SUMS.txt — przerwano aktualizację.".into(),
                )
            })?;

        let expected = parse_sha256_sum(&text, name).ok_or_else(|| {
            EngineError::InvalidRequest(format!(
                "Plik SHA256SUMS.txt nie zawiera sumy dla {name} — przerwano aktualizację."
            ))
        })?;
        let path = portable_exe.to_path_buf();
        let actual = tokio::task::spawn_blocking(move || compute_file_sha256(&path))
            .await
            .map_err(|e| EngineError::InvalidRequest(e.to_string()))?
            .map_err(EngineError::InvalidRequest)?;
        if actual != expected {
            return Err(EngineError::InvalidRequest(
                "Suma kontrolna SHA-256 pobranego pliku nie zgadza się — przerwano aktualizację."
                    .into(),
            ));
        }
        Ok(())
    }
}
