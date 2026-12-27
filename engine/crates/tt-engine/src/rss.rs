use std::collections::HashSet;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use regex_automata::meta::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::types::{AddTorrentRequest, EngineError, RssMatchNotification};

const MAX_RSS_BODY_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RssFeedItem {
    pub title: String,
    pub link: String,
    pub magnet_or_torrent: String,
    pub pub_date: String,
    #[serde(default)]
    pub downloaded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RssFeed {
    pub id: String,
    pub url: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub last_checked_unix: u64,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub items: Vec<RssFeedItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RssRule {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub feed_id: Option<String>,
    #[serde(default)]
    pub contains: String,
    #[serde(default)]
    pub regex_pattern: String,
    #[serde(default)]
    pub not_contains: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub download_dir: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RssState {
    #[serde(default)]
    pub feeds: Vec<RssFeed>,
    #[serde(default)]
    pub rules: Vec<RssRule>,
    #[serde(default)]
    pub seen_links: HashSet<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AddRssFeedRequest {
    pub url: String,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AddRssRuleRequest {
    pub name: String,
    #[serde(default)]
    pub feed_id: Option<String>,
    #[serde(default)]
    pub contains: String,
    #[serde(default)]
    pub regex_pattern: String,
    #[serde(default)]
    pub not_contains: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub download_dir: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

pub struct RssManager {
    path: PathBuf,
    http: Client,
    bound_http: Mutex<Option<(IpAddr, Client)>>,
    pub state: RwLock<RssState>,
    pub recent_matches: RwLock<Vec<RssMatchNotification>>,
}

impl RssManager {
    pub fn load(path: PathBuf) -> Self {
        let initial: RssState = std::fs::read(&path)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        let http = Client::builder()
            .user_agent("TurboTorrent/1.0.0")
            .timeout(std::time::Duration::from_secs(12))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            path,
            http,
            bound_http: Mutex::new(None),
            state: RwLock::new(initial),
            recent_matches: RwLock::new(Vec::new()),
        }
    }

    fn client_for_bind(&self, bind_ip: Option<IpAddr>) -> Result<Client, String> {
        let Some(ip) = bind_ip else {
            return Ok(self.http.clone());
        };
        if let Ok(guard) = self.bound_http.lock() {
            if let Some((cached_ip, ref c)) = *guard {
                if cached_ip == ip {
                    return Ok(c.clone());
                }
            }
        }
        let client = Client::builder()
            .user_agent("TurboTorrent/1.0.0")
            .local_address(ip)
            .timeout(std::time::Duration::from_secs(12))
            .build()
            .map_err(|e| format!("Błąd wiązania HTTP RSS: {e}"))?;
        if let Ok(mut guard) = self.bound_http.lock() {
            *guard = Some((ip, client.clone()));
        }
        Ok(client)
    }

    pub async fn save(&self) {
        let st = self.state.read().await.clone();
        if let Some(parent) = self.path.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        if let Ok(json) = serde_json::to_vec_pretty(&st) {
            let _ = tokio::fs::write(&self.path, json).await;
        }
    }

    pub async fn get_state(&self) -> RssState {
        self.state.read().await.clone()
    }

    pub async fn add_feed(&self, req: AddRssFeedRequest) -> Result<RssFeed, EngineError> {
        let url = req.url.trim().to_string();
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return Err(EngineError::InvalidRequest(
                "adres kanału RSS musi zaczynać się od http:// lub https://".into(),
            ));
        }
        let id = format!(
            "feed_{:x}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_micros())
                .unwrap_or(1)
        );
        let name = req
            .name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                url.split("://")
                    .nth(1)
                    .and_then(|s| s.split('/').next())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Kanał RSS")
                    .to_string()
            });
        let feed = RssFeed {
            id,
            url,
            name,
            enabled: true,
            last_checked_unix: 0,
            last_error: None,
            items: Vec::new(),
        };
        self.state.write().await.feeds.push(feed.clone());
        self.save().await;
        Ok(feed)
    }

    pub async fn remove_feed(&self, id: &str) {
        let mut st = self.state.write().await;
        st.feeds.retain(|f| f.id != id);
        drop(st);
        self.save().await;
    }

    pub async fn add_rule(&self, req: AddRssRuleRequest) -> Result<RssRule, EngineError> {
        if !req.regex_pattern.trim().is_empty() && Regex::new(req.regex_pattern.trim()).is_err() {
            return Err(EngineError::InvalidRequest(
                "nieprawidłowe wyrażenie regularne w regule RSS".into(),
            ));
        }
        let id = format!(
            "rule_{:x}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_micros())
                .unwrap_or(1)
        );
        let rule = RssRule {
            id,
            name: if req.name.trim().is_empty() {
                "Reguła RSS".into()
            } else {
                req.name.trim().to_string()
            },
            feed_id: req.feed_id.filter(|s| !s.trim().is_empty()),
            contains: req.contains.trim().to_string(),
            regex_pattern: req.regex_pattern.trim().to_string(),
            not_contains: req.not_contains.trim().to_string(),
            category: req.category.trim().to_string(),
            download_dir: req.download_dir.trim().to_string(),
            enabled: req.enabled,
        };
        self.state.write().await.rules.push(rule.clone());
        self.save().await;
        Ok(rule)
    }

    pub async fn remove_rule(&self, id: &str) {
        let mut st = self.state.write().await;
        st.rules.retain(|r| r.id != id);
        drop(st);
        self.save().await;
    }

    pub async fn poll_once(&self) -> Vec<(String, String, AddTorrentRequest)> {
        self.poll_once_with_bind(None).await
    }

    pub async fn poll_once_with_bind(
        &self,
        bind_ip: Option<IpAddr>,
    ) -> Vec<(String, String, AddTorrentRequest)> {
        let feeds_snapshot = self.state.read().await.feeds.clone();
        let mut fetched_bodies: Vec<(String, Result<Vec<RssFeedItem>, String>)> = Vec::new();
        for feed in feeds_snapshot {
            if !feed.enabled {
                continue;
            }
            let res = match self.client_for_bind(bind_ip) {
                Err(e) => Err(e),
                Ok(client) => match client.get(&feed.url).send().await {
                    Ok(resp) => match resp.error_for_status() {
                        Err(e) => Err(e.to_string()),
                        Ok(ok_resp) => {
                            if ok_resp
                                .content_length()
                                .is_some_and(|len| len > MAX_RSS_BODY_BYTES as u64)
                            {
                                Err("Kanał RSS przekracza limit 16 MB".to_string())
                            } else {
                                match ok_resp.bytes().await {
                                    Ok(bytes) if bytes.len() > MAX_RSS_BODY_BYTES => {
                                        Err("Kanał RSS przekracza limit 16 MB".to_string())
                                    }
                                    Ok(bytes) => {
                                        let txt = String::from_utf8_lossy(&bytes);
                                        Ok(parse_rss_or_atom(&txt))
                                    }
                                    Err(e) => Err(e.to_string()),
                                }
                            }
                        }
                    },
                    Err(e) => Err(e.to_string()),
                },
            };
            fetched_bodies.push((feed.id, res));
        }

        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let mut to_download: Vec<(String, String, AddTorrentRequest)> = Vec::new();
        {
            let mut st = self.state.write().await;
            let rules = st.rules.clone();
            let seen_snapshot = st.seen_links.clone();
            let mut new_seen = Vec::new();

            for (feed_id, outcome) in fetched_bodies {
                let Some(feed) = st.feeds.iter_mut().find(|f| f.id == feed_id) else {
                    continue;
                };
                feed.last_checked_unix = now_unix;
                match outcome {
                    Ok(mut items) => {
                        feed.last_error = None;
                        for item in &mut items {
                            let target = item.magnet_or_torrent.clone();
                            let already = seen_snapshot.contains(&target)
                                || seen_snapshot.contains(&item.link);
                            item.downloaded = already;
                            if !already {
                                for rule in &rules {
                                    if !rule.enabled {
                                        continue;
                                    }
                                    if let Some(ref rf) = rule.feed_id {
                                        if rf != &feed.id {
                                            continue;
                                        }
                                    }
                                    if rule_matches_title(rule, &item.title) {
                                        item.downloaded = true;
                                        new_seen.push(target.clone());
                                        let is_magnet =
                                            target.to_ascii_lowercase().starts_with("magnet:?");
                                        let mut req = AddTorrentRequest {
                                            download_dir: if rule.download_dir.is_empty() {
                                                None
                                            } else {
                                                Some(rule.download_dir.clone())
                                            },
                                            category: if rule.category.is_empty() {
                                                None
                                            } else {
                                                Some(rule.category.clone())
                                            },
                                            ..Default::default()
                                        };
                                        if is_magnet {
                                            req.magnet_uri = Some(target.clone());
                                        } else {
                                            // Caller downloads .torrent bytes over HTTP or adds URL
                                            req.torrent_path = Some(target.clone());
                                        }
                                        to_download.push((
                                            item.title.clone(),
                                            feed.name.clone(),
                                            req,
                                        ));
                                        break;
                                    }
                                }
                            }
                        }
                        items.truncate(50);
                        feed.items = items;
                    }
                    Err(e) => {
                        feed.last_error = Some(e);
                    }
                }
            }
            for k in new_seen {
                st.seen_links.insert(k);
            }
        }
        self.save().await;
        to_download
    }

    pub async fn mark_downloaded_target(&self, key: &str) {
        self.state.write().await.seen_links.insert(key.to_string());
        self.save().await;
    }

    pub async fn push_match_notification(&self, notif: RssMatchNotification) {
        let mut guard = self.recent_matches.write().await;
        if guard.len() >= 20 {
            guard.remove(0);
        }
        guard.push(notif);
    }

    pub async fn recent_notifications(&self) -> Vec<RssMatchNotification> {
        self.recent_matches.read().await.clone()
    }
}

pub fn rule_matches_title(rule: &RssRule, title: &str) -> bool {
    let lower_title = title.to_ascii_lowercase();
    if !rule.not_contains.trim().is_empty() {
        for excl in rule
            .not_contains
            .split([',', ';'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if lower_title.contains(&excl.to_ascii_lowercase()) {
                return false;
            }
        }
    }

    let has_contains = !rule.contains.trim().is_empty();
    let has_regex = !rule.regex_pattern.trim().is_empty();
    if !has_contains && !has_regex {
        return false;
    }

    if has_contains {
        let any_clause_matched = rule
            .contains
            .split([',', ';'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .any(|clause| {
                clause
                    .split_whitespace()
                    .all(|tok| lower_title.contains(&tok.to_ascii_lowercase()))
            });
        if !any_clause_matched {
            return false;
        }
    }

    if has_regex {
        let Ok(re) = Regex::new(rule.regex_pattern.trim()) else {
            return false;
        };
        if !re.is_match(title) {
            return false;
        }
    }

    true
}

pub fn parse_rss_or_atom(xml: &str) -> Vec<RssFeedItem> {
    let mut items = Vec::new();
    let mut rest = xml;
    let is_atom = !xml.contains("<item") && xml.contains("<entry");
    let (open_tag, close_tag) = if is_atom {
        ("<entry", "</entry>")
    } else {
        ("<item", "</item>")
    };

    while let Some(start) = rest.find(open_tag) {
        let after_start = &rest[start..];
        let Some(tag_close) = after_start.find('>') else {
            break;
        };
        let content_start = &after_start[tag_close + 1..];
        let Some(end) = content_start.find(close_tag) else {
            break;
        };
        let block = &content_start[..end];
        rest = &content_start[end + close_tag.len()..];

        let title = extract_xml_tag(block, "title").unwrap_or_default();
        let pub_date = extract_xml_tag(block, "pubDate")
            .or_else(|| extract_xml_tag(block, "updated"))
            .unwrap_or_default();
        let magnet_tag = extract_xml_tag(block, "magnetURI")
            .or_else(|| extract_xml_tag(block, "torrent:magnetURI"));
        let enclosure_url = extract_xml_attr(block, "enclosure", "url")
            .or_else(|| extract_xml_attr(block, "link", "href"));
        let link = extract_xml_tag(block, "link")
            .or_else(|| enclosure_url.clone())
            .unwrap_or_default();
        let magnet_or_torrent = magnet_tag
            .filter(|s| !s.is_empty())
            .or(enclosure_url)
            .unwrap_or_else(|| link.clone());

        if !title.is_empty() && !magnet_or_torrent.is_empty() {
            items.push(RssFeedItem {
                title,
                link: if link.is_empty() {
                    magnet_or_torrent.clone()
                } else {
                    link
                },
                magnet_or_torrent,
                pub_date,
                downloaded: false,
            });
        }
    }
    items
}

fn extract_xml_tag(block: &str, tag: &str) -> Option<String> {
    let needle = format!("<{tag}");
    let idx = block.find(&needle)?;
    let after = &block[idx + needle.len()..];
    let gt = after.find('>')?;
    let body = &after[gt + 1..];
    let end_needle = format!("</{tag}>");
    let end = body.find(&end_needle)?;
    Some(clean_xml_text(&body[..end]))
}

fn extract_xml_attr(block: &str, tag: &str, attr: &str) -> Option<String> {
    let needle = format!("<{tag}");
    let mut search = block;
    while let Some(idx) = search.find(&needle) {
        let after = &search[idx + needle.len()..];
        let gt = after.find('>')?;
        let attrs = &after[..gt];
        let attr_key = format!("{attr}=");
        if let Some(ak) = attrs.find(&attr_key) {
            let val_part = attrs[ak + attr_key.len()..].trim_start();
            if let Some(q) = val_part.chars().next().filter(|c| *c == '"' || *c == '\'') {
                let inner = &val_part[1..];
                if let Some(end_q) = inner.find(q) {
                    return Some(clean_xml_text(&inner[..end_q]));
                }
            }
        }
        search = &after[gt + 1..];
    }
    None
}

fn clean_xml_text(raw: &str) -> String {
    let trimmed = raw.trim();
    let stripped = if let Some(rest) = trimmed.strip_prefix("<![CDATA[") {
        rest.strip_suffix("]]>").unwrap_or(rest)
    } else {
        trimmed
    };
    stripped
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .trim()
        .to_string()
}
