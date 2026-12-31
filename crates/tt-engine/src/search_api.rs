use super::*;
impl TorrentEngine {
    pub async fn get_search_providers(&self) -> Vec<SearchProvider> {
        self.inner.search.get_providers().await
    }

    pub async fn update_search_providers(&self, list: Vec<SearchProvider>) -> Vec<SearchProvider> {
        self.inner.search.update_providers(list).await
    }

    pub async fn test_search_provider(&self, provider: SearchProvider) -> TestProviderResponse {
        let cfg = self.inner.config.read().await.clone();
        let (bound_ip, ks) = evaluate_interface_binding(&cfg.bind_interface);
        if ks && !is_loopback_url(&provider.url) {
            return TestProviderResponse {
                ok: false,
                message: "Blokada VPN aktywna — interfejs sieciowy odłączony".to_string(),
                latency_ms: 0,
            };
        }
        self.inner
            .search
            .test_provider_with_bind(&provider, bound_ip)
            .await
    }

    pub async fn search_torrents(&self, req: SearchQueryRequest) -> SearchResponse {
        let cfg = self.inner.config.read().await.clone();
        let (bound_ip, ks) = evaluate_interface_binding(&cfg.bind_interface);
        if ks {
            let has_non_loopback = self
                .inner
                .search
                .get_providers()
                .await
                .into_iter()
                .any(|p| p.enabled && !is_loopback_url(&p.url));
            if has_non_loopback {
                return SearchResponse {
                    query: req.query.trim().to_string(),
                    results: Vec::new(),
                    errors: vec![SearchProviderError {
                        provider_id: "killswitch".to_string(),
                        provider_name: "Kill-Switch VPN".to_string(),
                        error: "Blokada VPN aktywna — ruch zewnętrzny wstrzymany".to_string(),
                    }],
                    elapsed_ms: 0,
                };
            }
        }
        self.inner.search.search_with_bind(req, bound_ip).await
    }

    pub async fn detect_local_indexers(&self) -> Vec<DetectedIndexer> {
        self.inner.search.detect_local_indexers().await
    }

    pub async fn import_search_providers(
        &self,
        req: ImportProvidersRequest,
    ) -> Result<ImportProvidersResponse, EngineError> {
        let json_str = if !req.json_text.trim().is_empty() {
            req.json_text
        } else if !req.path.trim().is_empty() {
            tokio::fs::read_to_string(req.path.trim()).await?
        } else {
            return Err(EngineError::InvalidRequest(
                "podaj ścieżkę pliku JSON lub treść źródeł".into(),
            ));
        };
        let (imported, providers) = self
            .inner
            .search
            .import_providers_from_json(&json_str)
            .await
            .map_err(EngineError::InvalidRequest)?;
        Ok(ImportProvidersResponse {
            imported,
            providers,
        })
    }

    pub async fn export_search_providers(&self, path_str: &str) -> Result<usize, EngineError> {
        let p = PathBuf::from(path_str.trim());
        self.inner
            .search
            .export_providers_to_path(&p)
            .await
            .map_err(EngineError::InvalidRequest)
    }
}
