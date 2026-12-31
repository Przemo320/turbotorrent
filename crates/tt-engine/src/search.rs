use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use reqwest::Client;
use tokio::net::TcpStream;
use tokio::sync::RwLock;
use tokio::task::JoinSet;

const MAX_SEARCH_BODY_BYTES: usize = 16 * 1024 * 1024;

use crate::types::{
    DetectedIndexer, SearchProvider, SearchProviderError, SearchProviderKind, SearchQueryRequest,
    SearchResponse, SearchResultItem, TestProviderResponse,
};

pub fn default_builtin_providers() -> Vec<SearchProvider> {
    vec![
        SearchProvider {
            id: "builtin_archive_org".to_string(),
            name: "Archive.org (Otwarte zasoby)".to_string(),
            kind: SearchProviderKind::ArchiveOrg,
            url: "https://archive.org".to_string(),
            api_key: String::new(),
            enabled: true,
            builtin: true,
        },
        SearchProvider {
            id: "builtin_academic_torrents".to_string(),
            name: "Academic Torrents (Dane i nauka)".to_string(),
            kind: SearchProviderKind::Json,
            url: "https://academictorrents.com/apiv2/entries?search={query}".to_string(),
            api_key: String::new(),
            enabled: true,
            builtin: true,
        },
        SearchProvider {
            id: "builtin_foss_distro".to_string(),
            name: "FOSS Torrents (Linux i dystrybucje)".to_string(),
            kind: SearchProviderKind::Rss,
            url: "https://fosstorrents.com/feed/distribution.xml".to_string(),
            api_key: String::new(),
            enabled: true,
            builtin: true,
        },
        SearchProvider {
            id: "builtin_foss_software".to_string(),
            name: "FOSS Torrents (Oprogramowanie)".to_string(),
            kind: SearchProviderKind::Rss,
            url: "https://fosstorrents.com/feed/software.xml".to_string(),
            api_key: String::new(),
            enabled: true,
            builtin: true,
        },
        SearchProvider {
            id: "builtin_foss_games".to_string(),
            name: "FOSS Torrents (Otwarte gry)".to_string(),
            kind: SearchProviderKind::Rss,
            url: "https://fosstorrents.com/feed/game.xml".to_string(),
            api_key: String::new(),
            enabled: true,
            builtin: true,
        },
    ]
}

pub struct SearchManager {
    path: PathBuf,
    http: Client,
    bound_http: Mutex<Option<(IpAddr, Client)>>,
    providers: RwLock<Vec<SearchProvider>>,
}

impl SearchManager {
    pub fn load(path: PathBuf) -> Self {
        let loaded: Option<Vec<SearchProvider>> = std::fs::read(&path)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok());
        let providers = match loaded {
            Some(mut list) if !list.is_empty() => {
                let existing_ids: HashSet<String> = list.iter().map(|p| p.id.clone()).collect();
                for builtin in default_builtin_providers() {
                    if !existing_ids.contains(&builtin.id) {
                        list.push(builtin);
                    }
                }
                list
            }
            _ => default_builtin_providers(),
        };

        let http = Client::builder()
            .timeout(Duration::from_secs(10))
            .user_agent("TurboTorrent/1.0.0")
            .build()
            .unwrap_or_default();

        Self {
            path,
            http,
            bound_http: Mutex::new(None),
            providers: RwLock::new(providers),
        }
    }

    fn client_for_url_and_bind(
        &self,
        url: &str,
        bind_ip: Option<IpAddr>,
    ) -> Result<Client, String> {
        let Some(ip) = bind_ip else {
            return Ok(self.http.clone());
        };
        if is_loopback_http_url(url) {
            return Ok(self.http.clone());
        }
        if let Ok(guard) = self.bound_http.lock() {
            if let Some((cached_ip, ref c)) = *guard {
                if cached_ip == ip {
                    return Ok(c.clone());
                }
            }
        }
        let client = Client::builder()
            .timeout(Duration::from_secs(10))
            .user_agent("TurboTorrent/1.0.0")
            .local_address(ip)
            .build()
            .map_err(|e| format!("Błąd wiązania HTTP wyszukiwarki: {e}"))?;
        if let Ok(mut guard) = self.bound_http.lock() {
            *guard = Some((ip, client.clone()));
        }
        Ok(client)
    }

    pub async fn get_providers(&self) -> Vec<SearchProvider> {
        self.providers.read().await.clone()
    }

    pub async fn update_providers(&self, mut list: Vec<SearchProvider>) -> Vec<SearchProvider> {
        let mut seen_ids = HashSet::new();
        list.retain(|p| !p.id.trim().is_empty() && seen_ids.insert(p.id.clone()));
        *self.providers.write().await = list.clone();
        if let Some(parent) = self.path.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        if let Ok(json) = serde_json::to_vec_pretty(&list) {
            let _ = tokio::fs::write(&self.path, json).await;
        }
        list
    }

    pub async fn search(&self, req: SearchQueryRequest) -> SearchResponse {
        self.search_with_bind(req, None).await
    }

    pub async fn search_with_bind(
        &self,
        req: SearchQueryRequest,
        bind_ip: Option<IpAddr>,
    ) -> SearchResponse {
        let start = Instant::now();
        let query = req.query.trim().to_string();
        if query.is_empty() {
            return SearchResponse {
                query,
                results: Vec::new(),
                errors: Vec::new(),
                elapsed_ms: 0,
            };
        }

        let providers = self.providers.read().await.clone();
        let filter_ids: HashSet<String> = req.provider_ids.iter().cloned().collect();
        let active: Vec<SearchProvider> = providers
            .into_iter()
            .filter(|p| p.enabled && (filter_ids.is_empty() || filter_ids.contains(&p.id)))
            .collect();

        let mut join_set = JoinSet::new();
        for p in active {
            let client_res = self.client_for_url_and_bind(&p.url, bind_ip);
            let q = query.clone();
            let cat = req.category.clone();
            join_set.spawn(async move {
                let http = match client_res {
                    Ok(c) => c,
                    Err(err) => {
                        return Err(SearchProviderError {
                            provider_id: p.id,
                            provider_name: p.name,
                            error: err,
                        });
                    }
                };
                let res = tokio::time::timeout(
                    Duration::from_secs(11),
                    query_single_provider(&http, &p, &q, &cat),
                )
                .await;
                match res {
                    Ok(Ok(items)) => Ok(items),
                    Ok(Err(err)) => Err(SearchProviderError {
                        provider_id: p.id,
                        provider_name: p.name,
                        error: err,
                    }),
                    Err(_) => Err(SearchProviderError {
                        provider_id: p.id,
                        provider_name: p.name,
                        error: "Przekroczono limit czasu (timeout)".to_string(),
                    }),
                }
            });
        }

        let mut raw_results = Vec::new();
        let mut errors = Vec::new();
        while let Some(joined) = join_set.join_next().await {
            match joined {
                Ok(Ok(items)) => raw_results.extend(items),
                Ok(Err(err)) => errors.push(err),
                Err(e) => errors.push(SearchProviderError {
                    provider_id: "internal".to_string(),
                    provider_name: "Aggregator".to_string(),
                    error: e.to_string(),
                }),
            }
        }

        let mut results = deduplicate_results(raw_results);
        if req.min_seeders > 0 {
            results.retain(|r| r.seeders >= req.min_seeders);
        }
        let cat_filter = req.category.trim().to_ascii_lowercase();
        if !cat_filter.is_empty() && cat_filter != "all" {
            results.retain(|r| {
                r.category.is_empty() || r.category.to_ascii_lowercase().contains(&cat_filter)
            });
        }

        match req.sort_by.trim().to_ascii_lowercase().as_str() {
            "size" => results.sort_by(|a, b| {
                b.size_bytes
                    .cmp(&a.size_bytes)
                    .then_with(|| b.seeders.cmp(&a.seeders))
            }),
            "date" => results.sort_by(|a, b| {
                b.pub_date
                    .cmp(&a.pub_date)
                    .then_with(|| b.seeders.cmp(&a.seeders))
            }),
            _ => results.sort_by(|a, b| {
                b.seeders
                    .cmp(&a.seeders)
                    .then_with(|| b.size_bytes.cmp(&a.size_bytes))
            }),
        }

        SearchResponse {
            query,
            results,
            errors,
            elapsed_ms: start.elapsed().as_millis() as u64,
        }
    }

    pub async fn test_provider(&self, provider: &SearchProvider) -> TestProviderResponse {
        self.test_provider_with_bind(provider, None).await
    }

    pub async fn test_provider_with_bind(
        &self,
        provider: &SearchProvider,
        bind_ip: Option<IpAddr>,
    ) -> TestProviderResponse {
        let start = Instant::now();
        let http = match self.client_for_url_and_bind(&provider.url, bind_ip) {
            Ok(c) => c,
            Err(err) => {
                return TestProviderResponse {
                    ok: false,
                    message: err,
                    latency_ms: start.elapsed().as_millis() as u64,
                };
            }
        };
        match query_single_provider(&http, provider, "ubuntu", "").await {
            Ok(items) => TestProviderResponse {
                ok: true,
                message: format!(
                    "Połączenie OK (znaleziono {} pozycji testowych)",
                    items.len()
                ),
                latency_ms: start.elapsed().as_millis() as u64,
            },
            Err(err) => TestProviderResponse {
                ok: false,
                message: err,
                latency_ms: start.elapsed().as_millis() as u64,
            },
        }
    }

    pub async fn detect_local_indexers(&self) -> Vec<DetectedIndexer> {
        self.detect_local_indexers_at(9117, 9696).await
    }

    pub async fn detect_local_indexers_at(
        &self,
        jackett_port: u16,
        prowlarr_port: u16,
    ) -> Vec<DetectedIndexer> {
        let probe = |port: u16| async move {
            let addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port));
            tokio::time::timeout(Duration::from_millis(750), TcpStream::connect(addr))
                .await
                .map(|r| r.is_ok())
                .unwrap_or(false)
        };
        let (has_jackett, has_prowlarr) = tokio::join!(probe(jackett_port), probe(prowlarr_port));
        vec![
            DetectedIndexer {
                name: "Jackett (Wszystkie indeksery)".to_string(),
                kind: SearchProviderKind::Torznab,
                url: format!(
                    "http://127.0.0.1:{jackett_port}/api/v2.0/indexers/all/results/torznab"
                ),
                port: jackett_port,
                reachable: has_jackett,
                hint: if has_jackett {
                    "Wykryto działający lokalny serwer Jackett — wklej API Key i dodaj źródło."
                        .to_string()
                } else {
                    "Nie wykryto serwera na porcie 9117 (uruchom Jackett lub użyj własnego URL)."
                        .to_string()
                },
            },
            DetectedIndexer {
                name: "Prowlarr (Torznab)".to_string(),
                kind: SearchProviderKind::Torznab,
                url: format!("http://127.0.0.1:{prowlarr_port}/1/api"),
                port: prowlarr_port,
                reachable: has_prowlarr,
                hint: if has_prowlarr {
                    "Wykryto działający lokalny serwer Prowlarr — wklej API Key i sprawdź ID indeksera.".to_string()
                } else {
                    "Nie wykryto serwera na porcie 9696 (uruchom Prowlarr lub użyj własnego URL)."
                        .to_string()
                },
            },
        ]
    }

    pub async fn import_providers_from_json(
        &self,
        json_str: &str,
    ) -> Result<(usize, Vec<SearchProvider>), String> {
        let trimmed = json_str.trim();
        if trimmed.is_empty() {
            return Err("Plik JSON ze źródłami jest pusty".into());
        }
        let val: serde_json::Value =
            serde_json::from_str(trimmed).map_err(|e| format!("Nieprawidłowy JSON: {e}"))?;

        let raw_items: Vec<serde_json::Value> = if let Some(arr) = val.as_array() {
            arr.clone()
        } else if let Some(arr) = val.get("providers").and_then(|v| v.as_array()) {
            arr.clone()
        } else if val.is_object() {
            vec![val]
        } else {
            return Err("Oczekiwano tablicy źródeł JSON lub obiektu {\"providers\": [...]}".into());
        };

        let mut parsed = Vec::new();
        let now_us = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_micros())
            .unwrap_or(1);

        for (idx, item) in raw_items.into_iter().enumerate() {
            let mut prov: SearchProvider = serde_json::from_value(item)
                .map_err(|e| format!("Błędny format źródła #{}: {e}", idx + 1))?;
            if prov.name.trim().is_empty() || prov.url.trim().is_empty() {
                continue;
            }
            if prov.id.trim().is_empty() {
                prov.id = format!("imp_{now_us}_{idx}");
            }
            parsed.push(prov);
        }

        if parsed.is_empty() {
            return Err("Nie znaleziono żadnych poprawnych źródeł w pliku JSON".into());
        }

        let imported_count = parsed.len();
        let mut current = self.providers.read().await.clone();
        for new_p in parsed {
            if let Some(pos) = current.iter().position(|x| x.id == new_p.id) {
                current[pos] = new_p;
            } else {
                current.push(new_p);
            }
        }
        let saved = self.update_providers(current).await;
        Ok((imported_count, saved))
    }

    pub async fn export_providers_to_path(&self, path: &Path) -> Result<usize, String> {
        let list = self.get_providers().await;
        if let Some(parent) = path.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        let json = serde_json::to_vec_pretty(&list).map_err(|e| e.to_string())?;
        tokio::fs::write(path, json)
            .await
            .map_err(|e| format!("Błąd zapisu pliku JSON: {e}"))?;
        Ok(list.len())
    }
}

fn is_loopback_http_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    let after_scheme = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .unwrap_or(trimmed);
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    let host = if authority.starts_with('[') {
        authority
            .split(']')
            .next()
            .unwrap_or("")
            .trim_start_matches('[')
    } else {
        authority.split(':').next().unwrap_or("")
    };
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

async fn read_bounded_bytes(resp: reqwest::Response, label: &str) -> Result<Vec<u8>, String> {
    if resp
        .content_length()
        .is_some_and(|len| len > MAX_SEARCH_BODY_BYTES as u64)
    {
        return Err(format!("Odpowiedź {label} przekracza limit 16 MB"));
    }
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    if bytes.len() > MAX_SEARCH_BODY_BYTES {
        return Err(format!("Odpowiedź {label} przekracza limit 16 MB"));
    }
    Ok(bytes.to_vec())
}

async fn query_single_provider(
    http: &Client,
    p: &SearchProvider,
    query: &str,
    category: &str,
) -> Result<Vec<SearchResultItem>, String> {
    let encoded_q = url_encode_component(query);
    match p.kind {
        SearchProviderKind::ArchiveOrg => {
            let base = if p.url.trim().is_empty() {
                "https://archive.org"
            } else {
                p.url.trim().trim_end_matches('/')
            };
            let lucene_q =
                url_encode_component(&format!("({query}) AND format:\"Archive BitTorrent\""));
            let url = format!(
                "{base}/advancedsearch.php?q={lucene_q}&fl[]=identifier&fl[]=title&fl[]=item_size&fl[]=downloads&fl[]=date&fl[]=mediatype&rows=40&output=json"
            );
            let resp = http
                .get(&url)
                .send()
                .await
                .map_err(|e| format!("Błąd połączenia: {e}"))?
                .error_for_status()
                .map_err(|e| format!("Błąd HTTP: {e}"))?;
            let bytes = read_bounded_bytes(resp, "Archive.org").await?;
            let val: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|e| format!("Błędny JSON: {e}"))?;
            let docs = val
                .get("response")
                .and_then(|r| r.get("docs"))
                .and_then(|d| d.as_array())
                .cloned()
                .unwrap_or_default();

            let mut out = Vec::with_capacity(docs.len());
            for doc in docs {
                let Some(ident) = doc.get("identifier").and_then(|v| v.as_str()) else {
                    continue;
                };
                let title = doc
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or(ident)
                    .to_string();
                let size_bytes = doc
                    .get("item_size")
                    .and_then(|v| {
                        v.as_u64()
                            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                    })
                    .unwrap_or(0);
                let downloads = doc.get("downloads").and_then(|v| v.as_u64()).unwrap_or(1);
                let pub_date = doc
                    .get("date")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .chars()
                    .take(10)
                    .collect();
                let media = doc
                    .get("mediatype")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let torrent_url = format!("{base}/download/{ident}/{ident}_archive.torrent");
                let details_url = format!("{base}/details/{ident}");
                out.push(SearchResultItem {
                    title,
                    magnet_or_torrent: torrent_url,
                    info_hash: String::new(),
                    size_bytes,
                    seeders: (downloads.clamp(1, 5000)) as u32,
                    leechers: 0,
                    provider_id: p.id.clone(),
                    provider_name: p.name.clone(),
                    category: media,
                    pub_date,
                    details_url,
                });
            }
            Ok(out)
        }
        SearchProviderKind::Torznab => {
            let base = p.url.trim().trim_end_matches('/');
            if base.is_empty() {
                return Err("Brak adresu URL serwera Torznab".to_string());
            }
            let sep = if base.contains('?') { '&' } else { '?' };
            let mut url = format!("{base}{sep}t=search&q={encoded_q}");
            if !p.api_key.trim().is_empty() {
                url.push_str(&format!(
                    "&apikey={}",
                    url_encode_component(p.api_key.trim())
                ));
            }
            if let Some(cat_code) = map_torznab_category(category) {
                url.push_str(&format!("&cat={cat_code}"));
            }
            let resp = http
                .get(&url)
                .send()
                .await
                .map_err(|e| format!("Błąd połączenia Torznab: {e}"))?
                .error_for_status()
                .map_err(|e| format!("Błąd HTTP Torznab: {e}"))?;
            let bytes = read_bounded_bytes(resp, "Torznab").await?;
            let text = String::from_utf8_lossy(&bytes);
            parse_torznab_xml(&text, p)
        }
        SearchProviderKind::Rss => {
            let raw_url = p.url.trim();
            if raw_url.is_empty() {
                return Err("Brak adresu URL źródła RSS".to_string());
            }
            let has_placeholder = raw_url.contains("{query}");
            let url = if has_placeholder {
                raw_url.replace("{query}", &encoded_q)
            } else {
                raw_url.to_string()
            };
            let resp = http
                .get(&url)
                .send()
                .await
                .map_err(|e| format!("Błąd RSS: {e}"))?
                .error_for_status()
                .map_err(|e| format!("Błąd HTTP RSS: {e}"))?;
            let bytes = read_bounded_bytes(resp, "RSS").await?;
            let text = String::from_utf8_lossy(&bytes);
            let mut items = parse_torznab_xml(&text, p)?;
            if !has_placeholder {
                items.retain(|it| matches_local_query(&it.title, &it.category, query));
            }
            Ok(items)
        }
        SearchProviderKind::Json => {
            let raw_url = p.url.trim();
            if raw_url.is_empty() {
                return Err("Brak adresu URL źródła JSON".to_string());
            }
            let has_placeholder = raw_url.contains("{query}");
            let url = if has_placeholder {
                raw_url.replace("{query}", &encoded_q)
            } else {
                raw_url.to_string()
            };
            let mut req_b = http.get(&url);
            if !p.api_key.trim().is_empty() {
                req_b = req_b.bearer_auth(p.api_key.trim());
            }
            let resp = req_b
                .send()
                .await
                .map_err(|e| format!("Błąd JSON API: {e}"))?
                .error_for_status()
                .map_err(|e| format!("Błąd HTTP JSON: {e}"))?;
            let bytes = read_bounded_bytes(resp, "JSON").await?;
            let mut items = parse_json_search(&bytes, p)?;
            if !has_placeholder {
                items.retain(|it| matches_local_query(&it.title, &it.category, query));
            }
            Ok(items)
        }
    }
}

pub fn parse_torznab_xml(
    xml: &str,
    provider: &SearchProvider,
) -> Result<Vec<SearchResultItem>, String> {
    if let Some(err_block) = extract_tag_slice(xml, "error") {
        if let Some(desc) = extract_attr_value(err_block, "description") {
            return Err(format!("Torznab: {}", xml_unescape(desc)));
        }
    }

    let mut out = Vec::new();
    let item_tag = if xml.contains("<item") {
        "item"
    } else {
        "entry"
    };
    let mut cursor = 0usize;
    let open_pat = format!("<{item_tag}");
    let close_pat = format!("</{item_tag}>");

    while let Some(rel_start) = xml[cursor..].find(&open_pat) {
        let start = cursor + rel_start;
        let Some(rel_end) = xml[start..].find(&close_pat) else {
            break;
        };
        let block = &xml[start..start + rel_end + close_pat.len()];
        cursor = start + rel_end + close_pat.len();

        let title = extract_tag_text(block, "title")
            .map(xml_unescape)
            .unwrap_or_default()
            .trim()
            .to_string();
        if title.is_empty() {
            continue;
        }

        let link = extract_tag_text(block, "link")
            .map(xml_unescape)
            .unwrap_or_default()
            .trim()
            .to_string();
        let guid = extract_tag_text(block, "guid")
            .map(xml_unescape)
            .unwrap_or_default()
            .trim()
            .to_string();
        let details_url = extract_tag_text(block, "comments")
            .map(xml_unescape)
            .unwrap_or_else(|| {
                if link.starts_with("http") {
                    link.clone()
                } else {
                    String::new()
                }
            });
        let pub_date = extract_tag_text(block, "pubDate")
            .or_else(|| extract_tag_text(block, "updated"))
            .map(xml_unescape)
            .unwrap_or_default();

        let mut size_bytes: u64 = extract_tag_text(block, "size")
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0);

        let mut enclosure_url = String::new();
        let mut search_pos = 0usize;
        while let Some(enc_rel) = block[search_pos..].find("<enclosure") {
            let enc_start = search_pos + enc_rel;
            let Some(enc_end) = block[enc_start..].find('>') else {
                break;
            };
            let tag = &block[enc_start..=enc_start + enc_end];
            if let Some(u) = extract_attr_value(tag, "url") {
                enclosure_url = xml_unescape(u);
            }
            if size_bytes == 0 {
                if let Some(len) = extract_attr_value(tag, "length").and_then(|s| s.parse().ok()) {
                    size_bytes = len;
                }
            }
            search_pos = enc_start + enc_end + 1;
        }

        let mut seeders: u32 = 0;
        let mut peers: Option<u32> = None;
        let mut leechers: Option<u32> = None;
        let mut info_hash = String::new();
        let mut magnet_attr = String::new();
        let mut category = extract_tag_text(block, "category")
            .map(xml_unescape)
            .unwrap_or_default();

        // Parse <torznab:attr name="..." value="..."/> and <newznab:attr .../>
        let mut attr_pos = 0usize;
        while let Some(rel) = block[attr_pos..].find(":attr") {
            let tag_start = block[attr_pos..attr_pos + rel]
                .rfind('<')
                .map(|off| attr_pos + off)
                .unwrap_or(attr_pos + rel);
            let Some(tag_end_rel) = block[tag_start..].find('>') else {
                break;
            };
            let tag = &block[tag_start..=tag_start + tag_end_rel];
            attr_pos = tag_start + tag_end_rel + 1;

            let Some(name) = extract_attr_value(tag, "name") else {
                continue;
            };
            let Some(val) = extract_attr_value(tag, "value") else {
                continue;
            };
            let val = xml_unescape(val);
            match name.trim().to_ascii_lowercase().as_str() {
                "seeders" => seeders = val.trim().parse().unwrap_or(seeders),
                "leechers" => leechers = val.trim().parse().ok(),
                "peers" => peers = val.trim().parse().ok(),
                "size" => {
                    if let Ok(sz) = val.trim().parse::<u64>() {
                        if sz > 0 {
                            size_bytes = sz;
                        }
                    }
                }
                "infohash" => info_hash = val.trim().to_ascii_lowercase(),
                "magneturl" => magnet_attr = val.trim().to_string(),
                "category" if category.is_empty() => category = val.trim().to_string(),
                _ => {}
            }
        }

        let target = if !magnet_attr.is_empty() {
            magnet_attr
        } else if link.to_ascii_lowercase().starts_with("magnet:?") {
            link
        } else if !enclosure_url.is_empty() {
            enclosure_url
        } else if !link.is_empty() {
            link
        } else {
            guid
        };
        if target.is_empty() {
            continue;
        }
        if info_hash.is_empty() {
            info_hash = extract_info_hash_from_magnet(&target);
        }
        let resolved_leechers = leechers.unwrap_or_else(|| {
            peers
                .map(|total| total.saturating_sub(seeders))
                .unwrap_or(0)
        });

        out.push(SearchResultItem {
            title,
            magnet_or_torrent: target,
            info_hash,
            size_bytes,
            seeders,
            leechers: resolved_leechers,
            provider_id: provider.id.clone(),
            provider_name: provider.name.clone(),
            category,
            pub_date,
            details_url,
        });
    }

    Ok(out)
}

fn parse_json_search(
    bytes: &[u8],
    provider: &SearchProvider,
) -> Result<Vec<SearchResultItem>, String> {
    let val: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("Błędny JSON: {e}"))?;
    let arr = val
        .as_array()
        .or_else(|| val.get("results").and_then(|v| v.as_array()))
        .or_else(|| val.get("items").and_then(|v| v.as_array()))
        .or_else(|| val.get("torrents").and_then(|v| v.as_array()))
        .or_else(|| val.get("data").and_then(|v| v.as_array()))
        .cloned()
        .unwrap_or_default();

    let mut out = Vec::new();
    for item in arr {
        let title = item
            .get("title")
            .or_else(|| item.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if title.is_empty() {
            continue;
        }
        let mut magnet = item
            .get("magnet")
            .or_else(|| item.get("magnet_or_torrent"))
            .or_else(|| item.get("magnet_uri"))
            .or_else(|| item.get("torrent"))
            .or_else(|| item.get("link"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let mut ih = item
            .get("info_hash")
            .or_else(|| item.get("infohash"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if ih.is_empty() && !magnet.is_empty() {
            ih = extract_info_hash_from_magnet(&magnet);
        }
        if magnet.is_empty() && ih.len() == 40 && ih.chars().all(|c| c.is_ascii_hexdigit()) {
            magnet = format!(
                "magnet:?xt=urn:btih:{ih}&dn={}",
                url_encode_component(&title)
            );
        }
        if magnet.is_empty() {
            continue;
        }
        let size_bytes = item
            .get("size_bytes")
            .or_else(|| item.get("size"))
            .or_else(|| item.get("filesize"))
            .and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .unwrap_or(0);
        let seeders = item
            .get("seeders")
            .or_else(|| item.get("seeds"))
            .or_else(|| item.get("downloaders"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32;
        let leechers = item
            .get("leechers")
            .or_else(|| item.get("peers"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32;
        let category = item
            .get("category")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let pub_date = item
            .get("pub_date")
            .or_else(|| item.get("date"))
            .or_else(|| item.get("added"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let details_url = item
            .get("details_url")
            .or_else(|| item.get("url"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        out.push(SearchResultItem {
            title,
            magnet_or_torrent: magnet,
            info_hash: ih,
            size_bytes,
            seeders,
            leechers,
            provider_id: provider.id.clone(),
            provider_name: provider.name.clone(),
            category,
            pub_date,
            details_url,
        });
    }
    Ok(out)
}

pub fn extract_info_hash_from_magnet(uri: &str) -> String {
    let lower = uri.to_ascii_lowercase();
    let Some(idx) = lower.find("urn:btih:") else {
        return String::new();
    };
    let rest = &lower[idx + "urn:btih:".len()..];
    let raw: String = rest
        .chars()
        .take_while(|&c| c != '&' && !c.is_whitespace())
        .collect();
    if raw.len() == 40 && raw.chars().all(|c| c.is_ascii_hexdigit()) {
        return raw;
    }
    if raw.len() == 32 {
        if let Some(decoded) = decode_base32_20(&raw) {
            return hex::encode(decoded);
        }
    }
    String::new()
}

fn decode_base32_20(s: &str) -> Option<[u8; 20]> {
    let mut buffer: u64 = 0;
    let mut bits = 0u32;
    let mut out = Vec::with_capacity(20);
    for ch in s.to_ascii_uppercase().bytes() {
        let val = match ch {
            b'A'..=b'Z' => (ch - b'A') as u64,
            b'2'..=b'7' => (ch - b'2' + 26) as u64,
            _ => return None,
        };
        buffer = (buffer << 5) | val;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    out.try_into().ok()
}

pub fn deduplicate_results(items: Vec<SearchResultItem>) -> Vec<SearchResultItem> {
    let mut map: HashMap<String, SearchResultItem> = HashMap::with_capacity(items.len());
    for mut item in items {
        if item.info_hash.is_empty() {
            item.info_hash = extract_info_hash_from_magnet(&item.magnet_or_torrent);
        } else {
            item.info_hash = item.info_hash.trim().to_ascii_lowercase();
        }
        let key = if !item.info_hash.is_empty() {
            format!("ih:{}", item.info_hash)
        } else {
            format!("url:{}", item.magnet_or_torrent.trim().to_ascii_lowercase())
        };

        if let Some(existing) = map.get_mut(&key) {
            if item.seeders > existing.seeders {
                let prev_size = existing.size_bytes;
                let prev_date = existing.pub_date.clone();
                let prev_cat = existing.category.clone();
                *existing = item;
                if existing.size_bytes == 0 {
                    existing.size_bytes = prev_size;
                }
                if existing.pub_date.is_empty() {
                    existing.pub_date = prev_date;
                }
                if existing.category.is_empty() {
                    existing.category = prev_cat;
                }
            } else {
                if existing.size_bytes == 0 && item.size_bytes > 0 {
                    existing.size_bytes = item.size_bytes;
                }
                if existing.pub_date.is_empty() && !item.pub_date.is_empty() {
                    existing.pub_date = item.pub_date;
                }
                if existing.category.is_empty() && !item.category.is_empty() {
                    existing.category = item.category;
                }
            }
        } else {
            map.insert(key, item);
        }
    }
    map.into_values().collect()
}

fn map_torznab_category(cat: &str) -> Option<&'static str> {
    match cat.trim().to_ascii_lowercase().as_str() {
        "movies" | "filmy" => Some("2000"),
        "tv" | "seriale" | "series" => Some("5000"),
        "music" | "muzyka" | "audio" => Some("3000"),
        "games" | "gry" => Some("4050"),
        "software" | "programy" | "apps" => Some("4000"),
        "books" | "ksiazki" => Some("7000"),
        _ => None,
    }
}

fn url_encode_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else if b == b' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn extract_tag_slice<'a>(block: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}");
    let s = block.find(&open)?;
    let end = block[s..].find('>')?;
    Some(&block[s..=s + end])
}

fn extract_tag_text<'a>(block: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let s = block.find(&open)?;
    let after_open = block[s..].find('>')? + s + 1;
    let e = block[after_open..].find(&close)? + after_open;
    let inner = block[after_open..e].trim();
    if let Some(stripped) = inner.strip_prefix("<![CDATA[") {
        if let Some(end_cdata) = stripped.strip_suffix("]]>") {
            return Some(end_cdata);
        }
    }
    Some(inner)
}

fn extract_attr_value<'a>(tag: &'a str, attr: &str) -> Option<&'a str> {
    for quote in ['"', '\''] {
        let needle = format!("{attr}={quote}");
        if let Some(idx) = tag.find(&needle) {
            let start = idx + needle.len();
            if let Some(end) = tag[start..].find(quote) {
                return Some(&tag[start..start + end]);
            }
        }
    }
    None
}

fn xml_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
}

fn matches_local_query(title: &str, category: &str, query: &str) -> bool {
    let hay = format!(
        "{} {}",
        title.to_ascii_lowercase(),
        category.to_ascii_lowercase()
    );
    query
        .split_whitespace()
        .all(|tok| hay.contains(&tok.to_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_torznab_xml_parser() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
  <channel>
    <item>
      <title><![CDATA[Ubuntu 24.04.1 Desktop amd64]]></title>
      <guid>12345</guid>
      <link>https://indexer.local/dl/123.torrent</link>
      <pubDate>Thu, 03 Dec 2026 10:00:00 +0000</pubDate>
      <size>6123456789</size>
      <enclosure url="https://indexer.local/dl/123.torrent" length="6123456789" type="application/x-bittorrent" />
      <torznab:attr name="seeders" value="420" />
      <torznab:attr name="peers" value="485" />
      <torznab:attr name="infohash" value="AABBCCDDEEFF00112233445566778899AABBCCDD" />
      <torznab:attr name="magneturl" value="magnet:?xt=urn:btih:aabbccddeeff00112233445566778899aabbccdd&amp;dn=Ubuntu" />
      <torznab:attr name="category" value="Software" />
    </item>
  </channel>
</rss>"#;

        let prov = SearchProvider {
            id: "tz1".into(),
            name: "Local Torznab".into(),
            kind: SearchProviderKind::Torznab,
            url: "http://127.0.0.1/api".into(),
            api_key: String::new(),
            enabled: true,
            builtin: false,
        };
        let items = parse_torznab_xml(xml, &prov).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Ubuntu 24.04.1 Desktop amd64");
        assert_eq!(items[0].seeders, 420);
        assert_eq!(items[0].leechers, 65);
        assert_eq!(items[0].size_bytes, 6_123_456_789);
        assert_eq!(
            items[0].info_hash,
            "aabbccddeeff00112233445566778899aabbccdd"
        );
        assert!(items[0].magnet_or_torrent.starts_with("magnet:?"));
        assert_eq!(items[0].category, "Software");
    }

    #[test]
    fn test_search_deduplication_by_info_hash() {
        let items = vec![
            SearchResultItem {
                title: "Debian ISO (Mirror A)".into(),
                magnet_or_torrent: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"
                    .into(),
                info_hash: String::new(),
                size_bytes: 700_000_000,
                seeders: 15,
                leechers: 2,
                provider_id: "p1".into(),
                provider_name: "Feed A".into(),
                category: "ISO".into(),
                pub_date: "2026-12-01".into(),
                details_url: String::new(),
            },
            SearchResultItem {
                title: "Debian ISO (Mirror B)".into(),
                magnet_or_torrent: "magnet:?xt=urn:btih:0123456789ABCDEF0123456789ABCDEF01234567"
                    .into(),
                info_hash: "0123456789abcdef0123456789abcdef01234567".into(),
                size_bytes: 0,
                seeders: 190,
                leechers: 20,
                provider_id: "p2".into(),
                provider_name: "Feed B".into(),
                category: String::new(),
                pub_date: String::new(),
                details_url: String::new(),
            },
        ];

        let deduped = deduplicate_results(items);
        assert_eq!(deduped.len(), 1);
        assert_eq!(deduped[0].seeders, 190);
        assert_eq!(deduped[0].provider_name, "Feed B");
        assert_eq!(deduped[0].size_bytes, 700_000_000);
        assert_eq!(deduped[0].category, "ISO");
        assert_eq!(deduped[0].pub_date, "2026-12-01");
    }

    #[test]
    fn test_rss_static_feed_local_query_filter() {
        let xml = r#"<rss><channel>
            <item><title>Ubuntu 24.04 Desktop</title><link>https://example.org/u.torrent</link><category>Linux</category></item>
            <item><title>Fedora 41 Workstation</title><link>https://example.org/f.torrent</link><category>Linux</category></item>
        </channel></rss>"#;
        let p = default_builtin_providers()[2].clone();
        let mut items = parse_torznab_xml(xml, &p).unwrap();
        items.retain(|it| matches_local_query(&it.title, &it.category, "ubuntu 24"));
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Ubuntu 24.04 Desktop");
    }

    #[test]
    fn test_json_infohash_magnet_synthesis() {
        let json = br#"[{"name":"ImageNet Sample Dataset","infohash":"0123456789abcdef0123456789abcdef01234567","size":123456,"category":"Datasets","date":"2026-12-01"}]"#;
        let p = default_builtin_providers()[1].clone();
        let items = parse_json_search(json, &p).unwrap();
        assert_eq!(items.len(), 1);
        assert!(items[0]
            .magnet_or_torrent
            .starts_with("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"));
        assert_eq!(items[0].size_bytes, 123_456);
    }

    #[tokio::test]
    async fn test_import_providers_json_merges_cleanly() {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("tt_imp_{uniq}.json"));
        let mgr = SearchManager::load(path.clone());
        let before = mgr.get_providers().await.len();
        assert!(before >= 5);

        let import_json = r#"{
            "providers": [
                {"id": "custom_tz", "name": "My Jackett", "kind": "torznab", "url": "http://127.0.0.1:9117/api/v2.0/indexers/all/results/torznab", "api_key": "abc", "enabled": true}
            ]
        }"#;
        let (count, all) = mgr.import_providers_from_json(import_json).await.unwrap();
        assert_eq!(count, 1);
        assert_eq!(all.len(), before + 1);
        assert!(all
            .iter()
            .any(|p| p.id == "custom_tz" && p.api_key == "abc"));

        let out_export = std::env::temp_dir().join(format!("tt_exp_{uniq}.json"));
        let exported = mgr.export_providers_to_path(&out_export).await.unwrap();
        assert_eq!(exported, all.len());

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&out_export);
    }

    #[tokio::test]
    async fn test_detect_local_indexer_on_mock_port() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mock_port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let _ = listener.accept().await;
        });
        let path = std::env::temp_dir().join("tt_detect_unused.json");
        let mgr = SearchManager::load(path);
        let detected = mgr.detect_local_indexers_at(mock_port, 65534).await;
        assert_eq!(detected.len(), 2);
        assert!(detected[0].reachable);
        assert_eq!(detected[0].port, mock_port);
    }
}
