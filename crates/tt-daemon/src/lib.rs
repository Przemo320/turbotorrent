use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderValue, Method, Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tt_engine::{
    format_logs_text, list_logs, list_network_interfaces, push_log, AddRssFeedRequest,
    AddRssRuleRequest, AddTorrentRequest, AddTrackerRequest, BulkTorrentRequest, CategoryConfig,
    CreateTorrentRequest, CreateTorrentResponse, EngineConfig, EngineError, ExportProvidersRequest,
    ImportProvidersRequest, MoveStorageRequest, PortCheckRequest, PowerActionRequest,
    QueueActionRequest, SearchProvider, SearchQueryRequest, TorrentEngine, TorrentPreview,
    UpdateCheckRequest, UpdateTorrentOptions,
};

#[derive(Clone)]
pub struct AppState {
    pub engine: TorrentEngine,
    pub shutdown_notify: Arc<Notify>,
    pub cli_auth_token: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct DeleteQuery {
    #[serde(default)]
    pub delete_files: bool,
}

#[derive(Debug, Deserialize, Default)]
pub struct LogsQuery {
    #[serde(default)]
    pub after_id: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct ExportLogsRequest {
    pub path: String,
}

#[derive(Debug, Deserialize)]
pub struct RssDownloadRequest {
    pub link: String,
    #[serde(default)]
    pub category: Option<String>,
}

#[derive(Debug, Serialize)]
struct ApiErrorBody {
    error: String,
}

fn api_err(err: EngineError) -> (StatusCode, Json<ApiErrorBody>) {
    let code = match err {
        EngineError::NotFound(_) => StatusCode::NOT_FOUND,
        EngineError::AlreadyExists(_) => StatusCode::CONFLICT,
        EngineError::InvalidRequest(_) | EngineError::Proto(_) => StatusCode::BAD_REQUEST,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (
        code,
        Json(ApiErrorBody {
            error: err.to_string(),
        }),
    )
}

async fn cors_middleware(req: Request<axum::body::Body>, next: Next) -> Response {
    let origin_hdr = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    if req.method() == Method::OPTIONS {
        let mut resp = StatusCode::NO_CONTENT.into_response();
        attach_cors_headers(resp.headers_mut(), origin_hdr.as_deref());
        return resp;
    }
    let mut resp = next.run(req).await;
    attach_cors_headers(resp.headers_mut(), origin_hdr.as_deref());
    resp
}

fn is_token_match(expected: &str, supplied: &str) -> bool {
    let e = expected.as_bytes();
    let s = supplied.as_bytes();
    if e.len() != s.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&eb, &sb) in e.iter().zip(s.iter()) {
        diff |= eb ^ sb;
    }
    diff == 0
}

async fn auth_middleware(
    State(state): State<AppState>,
    req: Request<axum::body::Body>,
    next: Next,
) -> Response {
    let path = req.uri().path();
    if req.method() == Method::OPTIONS || path == "/api/health" {
        return next.run(req).await;
    }

    let cfg_token = state.engine.get_config().await.api_auth_token;
    let cfg_trimmed = cfg_token.trim().to_string();
    let cli_trimmed = state
        .cli_auth_token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let mut accepted: Vec<&str> = Vec::new();
    if let Some(ref c) = cli_trimmed {
        accepted.push(c.as_str());
    }
    if accepted.is_empty() && !cfg_trimmed.is_empty() {
        accepted.push(cfg_trimmed.as_str());
    }
    if accepted.is_empty() {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    let header_ok = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(|raw| {
            let trimmed = raw.trim();
            let candidate = trimmed
                .strip_prefix("Bearer ")
                .or_else(|| trimmed.strip_prefix("bearer "))
                .map(str::trim)
                .unwrap_or(trimmed);
            accepted.iter().any(|exp| is_token_match(exp, candidate))
        })
        .unwrap_or(false);

    if header_ok {
        next.run(req).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            Json(ApiErrorBody {
                error: "Wymagana autoryzacja tokenem (Authorization: Bearer <token>)".into(),
            }),
        )
            .into_response()
    }
}

fn is_loopback_origin(origin: &str) -> bool {
    let lower = origin.trim().to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix("http://") {
        r
    } else if let Some(r) = lower.strip_prefix("https://") {
        r
    } else {
        return false;
    };
    let host_port = rest.split('/').next().unwrap_or("");
    host_port == "localhost"
        || host_port.starts_with("localhost:")
        || host_port == "127.0.0.1"
        || host_port.starts_with("127.0.0.1:")
        || host_port == "[::1]"
        || host_port.starts_with("[::1]:")
}

fn attach_cors_headers(headers: &mut axum::http::HeaderMap, origin: Option<&str>) {
    headers.insert(header::VARY, HeaderValue::from_static("Origin"));
    if let Some(orig) = origin {
        if is_loopback_origin(orig) {
            if let Ok(val) = HeaderValue::from_str(orig.trim()) {
                headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, val);
            }
        }
    }
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, PUT, DELETE, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("Content-Type, Authorization"),
    );
}

mod media;
pub use media::play;
pub async fn start_panel(
    engine: TorrentEngine,
    port: u16,
    token: String,
) -> Result<u16, std::io::Error> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
    let bound = listener.local_addr()?.port();
    let app = build_router(AppState {
        engine,
        shutdown_notify: Arc::new(Notify::new()),
        cli_auth_token: Some(token),
    });
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok(bound)
}
pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/stream/:id/:file",get(media::serve))
        .route("/api/health", get(handle_health))
        .route("/api/torrents", get(handle_list_torrents).post(handle_add_torrent))
        .route("/api/torrents/preview", post(handle_preview_torrent))
        .route("/api/torrents/create", post(handle_create_torrent))
        .route("/api/torrents/bulk", post(handle_bulk_torrents))
        .route("/api/torrents/:id", delete(handle_delete_torrent))
        .route("/api/torrents/:id/pause", post(handle_pause_torrent))
        .route("/api/torrents/:id/resume", post(handle_resume_torrent))
        .route("/api/torrents/:id/recheck", post(handle_recheck_torrent))
        .route("/api/torrents/:id/move", post(handle_move_torrent))
        .route("/api/torrents/:id/queue", post(handle_queue_action))
        .route("/api/torrents/:id/details", get(handle_torrent_details))
        .route("/api/torrents/:id/options", post(handle_update_options))
        .route("/api/torrents/:id/reannounce", post(handle_reannounce_torrent))
        .route("/api/torrents/:id/trackers", post(handle_add_tracker))
        .route("/api/pause-all", post(handle_pause_all))
        .route("/api/resume-all", post(handle_resume_all))
        .route("/api/config", get(handle_get_config).put(handle_put_config))
        .route("/api/categories", get(handle_get_categories).put(handle_put_categories))
        .route("/api/rss", get(handle_get_rss))
        .route("/api/rss/feeds", post(handle_add_rss_feed))
        .route("/api/rss/feeds/:id", delete(handle_delete_rss_feed))
        .route("/api/rss/rules", post(handle_add_rss_rule))
        .route("/api/rss/rules/:id", delete(handle_delete_rss_rule))
        .route("/api/rss/refresh", post(handle_refresh_rss))
        .route("/api/rss/download", post(handle_download_rss_item))
        .route("/api/logs", get(handle_get_logs))
        .route("/api/logs/export", post(handle_export_logs))
        .route("/api/port-check", post(handle_port_check))
        .route("/api/interfaces", get(handle_list_interfaces))
        .route("/api/check-update", post(handle_check_update))
        .route(
            "/api/search/providers",
            get(handle_get_search_providers).put(handle_put_search_providers),
        )
        .route("/api/search/providers/test", post(handle_test_search_provider))
        .route(
            "/api/search/providers/import",
            post(handle_import_search_providers),
        )
        .route(
            "/api/search/providers/export",
            post(handle_export_search_providers),
        )
        .route("/api/search/detect-local", post(handle_detect_local_indexers))
        .route("/api/search", post(handle_search_torrents))
        .route("/api/system/power-action", post(handle_power_action))
        .route("/api/shutdown", post(handle_shutdown))
        .route("/api/ws", get(handle_ws_upgrade))
        .layer(middleware::from_fn_with_state(state.clone(), auth_middleware))
        .layer(middleware::from_fn(cors_middleware))
        .route("/",get(||async{([("cache-control","no-store"),("content-security-policy","default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'")],axum::response::Html(include_str!("panel.html")))}))
        .with_state(state)
}

async fn handle_health(State(state): State<AppState>) -> impl IntoResponse {
    Json(serde_json::json!({
        "status": "ok",
        "engine": "TurboTorrent",
        "version": env!("CARGO_PKG_VERSION"),
        "listen_port": state.engine.listen_port(),
    }))
}

async fn handle_list_torrents(State(state): State<AppState>) -> impl IntoResponse {
    Json(state.engine.list_torrents().await)
}

async fn handle_add_torrent(
    State(state): State<AppState>,
    Json(req): Json<AddTorrentRequest>,
) -> Result<(StatusCode, Json<tt_engine::TorrentSummary>), (StatusCode, Json<ApiErrorBody>)> {
    let summary = state.engine.add_torrent(req).await.map_err(api_err)?;
    Ok((StatusCode::CREATED, Json(summary)))
}

async fn handle_preview_torrent(
    State(state): State<AppState>,
    Json(req): Json<AddTorrentRequest>,
) -> Result<Json<TorrentPreview>, (StatusCode, Json<ApiErrorBody>)> {
    let preview = state.engine.preview_torrent(req).await.map_err(api_err)?;
    Ok(Json(preview))
}

async fn handle_create_torrent(
    State(state): State<AppState>,
    Json(req): Json<CreateTorrentRequest>,
) -> Result<(StatusCode, Json<CreateTorrentResponse>), (StatusCode, Json<ApiErrorBody>)> {
    let created = state.engine.create_torrent(req).await.map_err(api_err)?;
    Ok((StatusCode::CREATED, Json(created)))
}

async fn handle_bulk_torrents(
    State(state): State<AppState>,
    Json(req): Json<BulkTorrentRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorBody>)> {
    let count = state.engine.bulk_action(req).await.map_err(api_err)?;
    Ok(Json(serde_json::json!({ "processed": count })))
}

async fn handle_update_options(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(opts): Json<UpdateTorrentOptions>,
) -> Result<Json<tt_engine::TorrentSummary>, (StatusCode, Json<ApiErrorBody>)> {
    let summary = state
        .engine
        .update_torrent_options(&id, opts)
        .await
        .map_err(api_err)?;
    Ok(Json(summary))
}

async fn handle_pause_torrent(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<tt_engine::TorrentSummary>, (StatusCode, Json<ApiErrorBody>)> {
    let summary = state.engine.pause_torrent(&id).await.map_err(api_err)?;
    Ok(Json(summary))
}

async fn handle_resume_torrent(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<tt_engine::TorrentSummary>, (StatusCode, Json<ApiErrorBody>)> {
    let summary = state.engine.resume_torrent(&id).await.map_err(api_err)?;
    Ok(Json(summary))
}

async fn handle_recheck_torrent(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<tt_engine::TorrentSummary>, (StatusCode, Json<ApiErrorBody>)> {
    let summary = state.engine.force_recheck(&id).await.map_err(api_err)?;
    Ok(Json(summary))
}

async fn handle_move_torrent(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<MoveStorageRequest>,
) -> Result<Json<tt_engine::TorrentSummary>, (StatusCode, Json<ApiErrorBody>)> {
    let summary = state
        .engine
        .move_torrent_storage(&id, req.new_dir)
        .await
        .map_err(api_err)?;
    Ok(Json(summary))
}

async fn handle_queue_action(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<QueueActionRequest>,
) -> Result<Json<Vec<tt_engine::TorrentSummary>>, (StatusCode, Json<ApiErrorBody>)> {
    let list = state
        .engine
        .move_in_queue(&id, &req.action)
        .await
        .map_err(api_err)?;
    Ok(Json(list))
}

async fn handle_delete_torrent(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<DeleteQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorBody>)> {
    state
        .engine
        .remove_torrent(&id, q.delete_files)
        .await
        .map_err(api_err)?;
    Ok(Json(serde_json::json!({ "removed": true, "id": id })))
}

async fn handle_torrent_details(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<tt_engine::TorrentDetails>, (StatusCode, Json<ApiErrorBody>)> {
    let details = state.engine.get_details(&id).await.map_err(api_err)?;
    Ok(Json(details))
}

async fn handle_reannounce_torrent(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorBody>)> {
    state
        .engine
        .reannounce_torrent(&id)
        .await
        .map_err(api_err)?;
    Ok(Json(serde_json::json!({ "reannounced": true })))
}

async fn handle_add_tracker(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<AddTrackerRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorBody>)> {
    state
        .engine
        .add_tracker(&id, req.url)
        .await
        .map_err(api_err)?;
    Ok(Json(serde_json::json!({ "added": true })))
}

async fn handle_pause_all(State(state): State<AppState>) -> impl IntoResponse {
    state.engine.pause_all().await;
    Json(serde_json::json!({ "paused_all": true }))
}

async fn handle_resume_all(State(state): State<AppState>) -> impl IntoResponse {
    state.engine.resume_all().await;
    Json(serde_json::json!({ "resumed_all": true }))
}

async fn handle_get_config(State(state): State<AppState>) -> impl IntoResponse {
    Json(state.engine.get_config().await)
}

async fn handle_put_config(
    State(state): State<AppState>,
    Json(cfg): Json<EngineConfig>,
) -> Result<Json<EngineConfig>, (StatusCode, Json<ApiErrorBody>)> {
    let updated = state.engine.update_config(cfg).await.map_err(api_err)?;
    Ok(Json(updated))
}

async fn handle_get_categories(State(state): State<AppState>) -> impl IntoResponse {
    Json(state.engine.get_categories().await)
}

async fn handle_put_categories(
    State(state): State<AppState>,
    Json(cats): Json<Vec<CategoryConfig>>,
) -> Result<Json<Vec<CategoryConfig>>, (StatusCode, Json<ApiErrorBody>)> {
    let saved = state
        .engine
        .update_categories(cats)
        .await
        .map_err(api_err)?;
    Ok(Json(saved))
}

async fn handle_get_rss(State(state): State<AppState>) -> impl IntoResponse {
    Json(state.engine.rss_state().await)
}

async fn handle_add_rss_feed(
    State(state): State<AppState>,
    Json(req): Json<AddRssFeedRequest>,
) -> Result<(StatusCode, Json<tt_engine::RssFeed>), (StatusCode, Json<ApiErrorBody>)> {
    let feed = state.engine.add_rss_feed(req).await.map_err(api_err)?;
    Ok((StatusCode::CREATED, Json(feed)))
}

async fn handle_delete_rss_feed(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    state.engine.remove_rss_feed(&id).await;
    Json(serde_json::json!({ "removed": true }))
}

async fn handle_add_rss_rule(
    State(state): State<AppState>,
    Json(req): Json<AddRssRuleRequest>,
) -> Result<(StatusCode, Json<tt_engine::RssRule>), (StatusCode, Json<ApiErrorBody>)> {
    let rule = state.engine.add_rss_rule(req).await.map_err(api_err)?;
    Ok((StatusCode::CREATED, Json(rule)))
}

async fn handle_delete_rss_rule(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    state.engine.remove_rss_rule(&id).await;
    Json(serde_json::json!({ "removed": true }))
}

async fn handle_refresh_rss(State(state): State<AppState>) -> impl IntoResponse {
    Json(state.engine.refresh_rss().await)
}

async fn handle_download_rss_item(
    State(state): State<AppState>,
    Json(req): Json<RssDownloadRequest>,
) -> Result<Json<tt_engine::TorrentSummary>, (StatusCode, Json<ApiErrorBody>)> {
    let summary = state
        .engine
        .download_rss_item(req.link, req.category)
        .await
        .map_err(api_err)?;
    Ok(Json(summary))
}

async fn handle_get_logs(Query(q): Query<LogsQuery>) -> impl IntoResponse {
    Json(list_logs(q.after_id))
}

async fn handle_export_logs(
    Json(req): Json<ExportLogsRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorBody>)> {
    let path = PathBuf::from(req.path.trim());
    if let Some(parent) = path.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    let text = format_logs_text();
    tokio::fs::write(&path, text)
        .await
        .map_err(|e| api_err(EngineError::Io(e)))?;
    Ok(Json(serde_json::json!({ "exported": true, "path": path })))
}

async fn handle_port_check(
    State(state): State<AppState>,
    body: Option<Json<PortCheckRequest>>,
) -> impl IntoResponse {
    let req = body.map(|Json(r)| r).unwrap_or_default();
    Json(state.engine.port_check(req).await)
}

async fn handle_list_interfaces() -> impl IntoResponse {
    let ifaces = tokio::task::spawn_blocking(list_network_interfaces)
        .await
        .unwrap_or_default();
    Json(ifaces)
}

async fn handle_check_update(
    State(state): State<AppState>,
    Json(req): Json<UpdateCheckRequest>,
) -> Result<Json<tt_engine::UpdateCheckResponse>, (StatusCode, Json<ApiErrorBody>)> {
    let res = state.engine.check_update(req).await.map_err(api_err)?;
    Ok(Json(res))
}

async fn handle_get_search_providers(State(state): State<AppState>) -> impl IntoResponse {
    Json(state.engine.get_search_providers().await)
}

async fn handle_put_search_providers(
    State(state): State<AppState>,
    Json(list): Json<Vec<SearchProvider>>,
) -> impl IntoResponse {
    Json(state.engine.update_search_providers(list).await)
}

async fn handle_test_search_provider(
    State(state): State<AppState>,
    Json(provider): Json<SearchProvider>,
) -> impl IntoResponse {
    Json(state.engine.test_search_provider(provider).await)
}

async fn handle_search_torrents(
    State(state): State<AppState>,
    Json(req): Json<SearchQueryRequest>,
) -> impl IntoResponse {
    Json(state.engine.search_torrents(req).await)
}

async fn handle_detect_local_indexers(State(state): State<AppState>) -> impl IntoResponse {
    Json(state.engine.detect_local_indexers().await)
}

async fn handle_import_search_providers(
    State(state): State<AppState>,
    Json(req): Json<ImportProvidersRequest>,
) -> Result<Json<tt_engine::ImportProvidersResponse>, (StatusCode, Json<ApiErrorBody>)> {
    let res = state
        .engine
        .import_search_providers(req)
        .await
        .map_err(api_err)?;
    Ok(Json(res))
}

async fn handle_export_search_providers(
    State(state): State<AppState>,
    Json(req): Json<ExportProvidersRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorBody>)> {
    let exported = state
        .engine
        .export_search_providers(&req.path)
        .await
        .map_err(api_err)?;
    Ok(Json(serde_json::json!({ "exported": exported })))
}

async fn handle_power_action(
    State(state): State<AppState>,
    Json(req): Json<PowerActionRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorBody>)> {
    state
        .engine
        .execute_power_action(&req.action)
        .await
        .map_err(api_err)?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn handle_shutdown(State(state): State<AppState>) -> impl IntoResponse {
    let eng = state.engine.clone();
    let notify = Arc::clone(&state.shutdown_notify);
    tokio::spawn(async move {
        eng.shutdown().await;
        notify.notify_waiters();
    });
    Json(serde_json::json!({ "shutting_down": true }))
}

async fn handle_ws_upgrade(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| stream_ws_telemetry(socket, state))
}

async fn stream_ws_telemetry(mut socket: WebSocket, state: AppState) {
    if let Ok(initial_json) = serde_json::to_string(&state.engine.build_ws_snapshot().await) {
        if socket.send(Message::Text(initial_json)).await.is_err() {
            return;
        }
    }

    let mut rx = state.engine.subscribe_ws();
    loop {
        tokio::select! {
            res = rx.recv() => {
                match res {
                    Ok(snap) => {
                        let Ok(text) = serde_json::to_string(&snap) else {
                            continue;
                        };
                        if socket.send(Message::Text(text)).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Ping(p))) => {
                        if socket.send(Message::Pong(p)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                }
            }
        }
    }
}

struct EngineLogLayer;

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for EngineLogLayer {
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        #[derive(Default)]
        struct MsgVisitor(String);
        impl tracing::field::Visit for MsgVisitor {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                if field.name() == "message" {
                    self.0 = format!("{value:?}");
                } else if self.0.is_empty() {
                    self.0 = format!("{}={value:?}", field.name());
                } else {
                    self.0.push_str(&format!(" {}={value:?}", field.name()));
                }
            }
        }
        let mut visitor = MsgVisitor::default();
        event.record(&mut visitor);
        let meta = event.metadata();
        push_log(meta.level().as_str(), meta.target(), visitor.0);
    }
}

fn parse_cli_args() -> (u16, Option<PathBuf>, Option<String>) {
    let mut port: u16 = 0;
    let mut config_dir: Option<PathBuf> = None;
    let mut auth_token: Option<String> = None;
    let mut args = std::env::args().skip(1);

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--port" | "-p" => {
                if let Some(val) = args.next() {
                    port = val.parse::<u16>().unwrap_or(0);
                }
            }
            "--config-dir" => {
                if let Some(val) = args.next() {
                    config_dir = Some(PathBuf::from(val));
                }
            }
            "--auth-token" => {
                if let Some(val) = args.next() {
                    let trimmed = val.trim().to_string();
                    if !trimmed.is_empty() {
                        auth_token = Some(trimmed);
                    }
                }
            }
            other if other.starts_with("--port=") => {
                if let Some(val) = other.strip_prefix("--port=") {
                    port = val.parse::<u16>().unwrap_or(0);
                }
            }
            other if other.starts_with("--auth-token=") => {
                if let Some(val) = other.strip_prefix("--auth-token=") {
                    let trimmed = val.trim().to_string();
                    if !trimmed.is_empty() {
                        auth_token = Some(trimmed);
                    }
                }
            }
            _ => {}
        }
    }
    if auth_token.is_none() {
        if let Ok(env_tok) = std::env::var("TT_AUTH_TOKEN") {
            let trimmed = env_tok.trim().to_string();
            if !trimmed.is_empty() {
                auth_token = Some(trimmed);
            }
        }
    }
    (port, config_dir, auth_token)
}

#[tokio::main]
pub async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let env_filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::registry()
        .with(env_filter)
        .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr))
        .with(EngineLogLayer)
        .init();

    let (requested_port, config_dir, mut cli_auth_token) = parse_cli_args();
    let engine = TorrentEngine::start(config_dir).await?;
    if cli_auth_token.is_none() && engine.get_config().await.api_auth_token.trim().is_empty() {
        let token = hex::encode(rand::random::<[u8; 32]>());
        println!("TOKEN:{token}");
        cli_auth_token = Some(token);
    }
    let shutdown_notify = Arc::new(Notify::new());

    let bind_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, requested_port));
    let listener = TcpListener::bind(bind_addr).await?;
    let actual_port = listener.local_addr()?.port();

    // Critical handshake line read by Flutter's DaemonManager over stdout
    println!("READY_PORT:{actual_port}");
    let _ = std::io::stdout().flush();

    let app_state = AppState {
        engine: engine.clone(),
        shutdown_notify: Arc::clone(&shutdown_notify),
        cli_auth_token,
    };
    let app = build_router(app_state);

    let shutdown_signal = async move {
        tokio::select! {
            _ = shutdown_notify.notified() => {}
            _ = tokio::signal::ctrl_c() => {
                engine.shutdown().await;
            }
        }
    };

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal)
        .await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::StatusCode;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn test_daemon_rest_api_lifecycle() {
        let tmp = std::env::temp_dir().join(format!(
            "tt_daemon_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let engine = TorrentEngine::start(Some(tmp.clone())).await.unwrap();
        let notify = Arc::new(Notify::new());
        let app = build_router(AppState {
            engine: engine.clone(),
            shutdown_notify: notify,
            cli_auth_token: None,
        });

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let mut sock = tokio::net::TcpStream::connect(addr).await.unwrap();
        sock.write_all(b"GET /api/health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut resp = String::new();
        sock.read_to_string(&mut resp).await.unwrap();
        assert!(resp.contains("200 OK"));
        assert!(resp.contains("\"status\":\"ok\""));

        let _ = Body::empty();
        assert_eq!(StatusCode::OK.as_u16(), 200);

        engine.shutdown().await;
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn test_daemon_auth_token_enforcement() {
        let tmp = std::env::temp_dir().join(format!(
            "tt_daemon_auth_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let engine = TorrentEngine::start(Some(tmp.clone())).await.unwrap();
        let notify = Arc::new(Notify::new());
        let app = build_router(AppState {
            engine: engine.clone(),
            shutdown_notify: notify,
            cli_auth_token: Some("sekret-123".into()),
        });

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        // /api/health works without token
        let mut s1 = tokio::net::TcpStream::connect(addr).await.unwrap();
        s1.write_all(b"GET /api/health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut r1 = String::new();
        s1.read_to_string(&mut r1).await.unwrap();
        assert!(r1.contains("200 OK"));

        // /api/torrents without token -> 401
        let mut s2 = tokio::net::TcpStream::connect(addr).await.unwrap();
        s2.write_all(b"GET /api/torrents HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut r2 = String::new();
        s2.read_to_string(&mut r2).await.unwrap();
        assert!(r2.contains("401 Unauthorized"));

        // /api/torrents with valid Bearer token -> 200
        let mut s3 = tokio::net::TcpStream::connect(addr).await.unwrap();
        s3.write_all(b"GET /api/torrents HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer sekret-123\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut r3 = String::new();
        s3.read_to_string(&mut r3).await.unwrap();
        assert!(r3.contains("200 OK"));

        // Non-loopback Origin must NOT receive Access-Control-Allow-Origin: *
        let mut s4 = tokio::net::TcpStream::connect(addr).await.unwrap();
        s4.write_all(
            b"GET /api/health HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://evil.example\r\nConnection: close\r\n\r\n",
        )
        .await
        .unwrap();
        let mut r4 = String::new();
        s4.read_to_string(&mut r4).await.unwrap();
        assert!(!r4
            .to_ascii_lowercase()
            .contains("access-control-allow-origin"));

        // Loopback Origin is reflected cleanly
        let mut s5 = tokio::net::TcpStream::connect(addr).await.unwrap();
        s5.write_all(
            b"GET /api/health HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://127.0.0.1:8080\r\nConnection: close\r\n\r\n",
        )
        .await
        .unwrap();
        let mut r5 = String::new();
        s5.read_to_string(&mut r5).await.unwrap();
        assert!(r5
            .to_ascii_lowercase()
            .contains("access-control-allow-origin: http://127.0.0.1:8080"));

        engine.shutdown().await;
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
