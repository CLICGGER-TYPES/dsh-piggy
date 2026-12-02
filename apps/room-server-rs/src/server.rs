//! HTTP/HTTPS 监听、请求信封校验、路由、trusted proxy 与 join 审核接线。

use std::convert::Infallible;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use axum::body::{to_bytes, Body};
use axum::extract::{ConnectInfo, State};
use axum::http::{header, HeaderValue, Method, Request, StatusCode};
use axum::response::Response;
use axum::Router;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use serde_json::{json, Map, Value};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tower::ServiceExt;

use crate::admin::{AdminFailure, AdminRoom, KickOutcome, KickTarget, PlayerRecord, RoomStatus};
use crate::audit::{events, AuditLog};
use crate::config::{
    Config, LimitsConfig, LogFormat, LogLevel, LoggingConfig, WhitelistMatch, WhitelistMode,
};
use crate::identity::{identity_fields, parse_identity, IdentityError};
use crate::moderation::{Ipv4Cidr, JoinDecision, JoinIdentity, JoinRejectReason, ModerationStore};
use crate::net::{
    forwarded_host, resolve_client, ClientInfo, ConnectionLimiter, JoinLimitParams, JoinLimiter,
    LimitRejection, WindowLimiter, CAPABILITIES_PER_IP, CAPABILITIES_WINDOW,
};
use crate::protocol::{allowed_keys, exact_keys, normalize_client_id, ROOM_MAX_BODY};
use crate::room::{ApiError, JoinLimit, KickFilter, Room, RoomOptions, StateOutcome, ROOM_IDLE};
use crate::room_code::format_room_code;
use crate::tls::{build_acceptor, TlsMaterials};
use crate::util::{format_timestamp, iso8601_now, json_safe_integer};

const AUTHORITY_TIMEOUT_FALLBACK_SECS: u64 = 5;
const CONNECTION_REJECT_BODY: &str = "{\"ok\":false,\"reason\":\"server-full\"}";

/// 运行期可注入的服务。旧 CLI/测试可以只给 `config`（甚至全空）。
#[derive(Clone, Default)]
pub struct ServerServices {
    pub moderation: Option<Arc<ModerationStore>>,
    pub audit: Option<Arc<AuditLog>>,
    pub config: Option<Arc<RwLock<Config>>>,
}

impl fmt::Debug for ServerServices {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ServerServices")
            .field("moderation", &self.moderation.is_some())
            .field("audit", &self.audit.is_some())
            .field("config", &self.config.is_some())
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct ServerOptions {
    pub code: String,
    pub listen_address: String,
    pub port: u16,
    pub advertised_host: String,
    pub advertised_port: Option<u16>,
    pub allow_public: bool,
    pub trust_proxy: bool,
    pub persistent: bool,
    pub authority: bool,
    pub authority_url: Option<String>,
    pub authority_secret: Option<String>,
    pub tls: Option<TlsMaterials>,
    pub log: bool,
    pub join_limit: Option<JoinLimit>,
    pub trusted_proxies: Vec<Ipv4Cidr>,
    pub room_max_players: usize,
    pub idle_timeout: Duration,
    pub logging: LoggingConfig,
    pub services: ServerServices,
}

impl Default for ServerOptions {
    fn default() -> Self {
        Self {
            code: "7K2M".to_string(),
            listen_address: "127.0.0.1".to_string(),
            port: 0,
            advertised_host: "127.0.0.1".to_string(),
            advertised_port: None,
            allow_public: false,
            trust_proxy: false,
            persistent: true,
            authority: false,
            authority_url: None,
            authority_secret: None,
            tls: None,
            log: false,
            join_limit: Some(JoinLimit::default()),
            trusted_proxies: Vec::new(),
            room_max_players: crate::protocol::ROOM_MAX_PLAYERS,
            idle_timeout: ROOM_IDLE,
            logging: LoggingConfig::default(),
            services: ServerServices::default(),
        }
    }
}

pub struct ServerHandle {
    port: u16,
    room: Arc<Room>,
    task: JoinHandle<()>,
}

impl ServerHandle {
    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn room(&self) -> Arc<Room> {
        self.room.clone()
    }

    pub fn subscribe(&self) -> watch::Receiver<Option<String>> {
        self.room.subscribe()
    }

    /// 主动关闭房间并等待监听循环退出。重复调用是安全的。
    pub async fn close(self) {
        self.room.close("closed");
        let _ = tokio::time::timeout(Duration::from_secs(3), self.task).await;
    }

    /// 等待房间关闭（例如 `--no-persistent` 的房主离开）。
    pub async fn wait(self) -> String {
        let _ = self.task.await;
        self.room.close_reason()
    }
}

struct Authority {
    url: String,
    secret: String,
    client: reqwest::Client,
}

struct App {
    room: Arc<Room>,
    authority: Option<Arc<Authority>>,
    moderation: Option<Arc<ModerationStore>>,
    audit: Option<Arc<AuditLog>>,
    config: Option<Arc<RwLock<Config>>>,
    trusted_proxies: Vec<Ipv4Cidr>,
    legacy_trust_proxy: bool,
    join_limiter: JoinLimiter,
    capabilities_limiter: WindowLimiter,
    logger: Logger,
}

fn build_authority(
    options: &ServerOptions,
    timeout_secs: u64,
) -> Result<Option<Arc<Authority>>, String> {
    match (&options.authority_url, &options.authority_secret) {
        (None, None) => Ok(None),
        (Some(url), Some(secret)) => {
            if secret.chars().count() < 16 {
                return Err("authority secret must be at least 16 characters".to_string());
            }
            let parsed =
                url::Url::parse(url).map_err(|_| "authority url is invalid".to_string())?;
            if parsed.scheme() != "http" && parsed.scheme() != "https" {
                return Err("authority url must be http or https".to_string());
            }
            if !matches!(
                parsed.host_str(),
                Some("127.0.0.1") | Some("localhost") | Some("::1")
            ) {
                return Err("authority must listen on loopback".to_string());
            }
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(timeout_secs.clamp(1, 120)))
                .build()
                .map_err(|_| "authority client failed".to_string())?;
            Ok(Some(Arc::new(Authority {
                url: url.clone(),
                secret: secret.clone(),
                client,
            })))
        }
        _ => Err("--authority-url and --authority-secret must be provided together".to_string()),
    }
}

pub async fn start_server(options: ServerOptions) -> Result<ServerHandle, String> {
    validate_listener(&options)?;
    let config_snapshot = read_config(&options.services.config);
    let authority_timeout = config_snapshot
        .as_ref()
        .map(|config| config.authority.timeout_secs)
        .unwrap_or(AUTHORITY_TIMEOUT_FALLBACK_SECS);
    let authority = build_authority(&options, authority_timeout)?;
    let authority_enabled = authority.is_some();
    let tls_acceptor = match options.tls.as_ref() {
        Some(materials) => Some(build_acceptor(materials)?),
        None => None,
    };

    let limits_fallback = config_snapshot
        .as_ref()
        .map(|config| config.limits.clone())
        .unwrap_or_default();
    let room_max_players = config_snapshot
        .as_ref()
        .map(|config| config.room.max_players)
        .unwrap_or(options.room_max_players);
    let idle_timeout = config_snapshot
        .as_ref()
        .map(|config| Duration::from_secs(config.room.idle_timeout_secs))
        .unwrap_or(options.idle_timeout);
    let logging = config_snapshot
        .as_ref()
        .map(|config| config.logging.clone())
        .unwrap_or_else(|| options.logging.clone());
    let trusted_proxies = if let Some(config) = &config_snapshot {
        parse_trusted_proxies(&config.server.trusted_proxies)
    } else {
        options.trusted_proxies.clone()
    };

    let listen_ip: Ipv4Addr = options
        .listen_address
        .parse()
        .map_err(|_| "room listener must be an IPv4 address".to_string())?;
    let listener = TcpListener::bind(SocketAddr::new(IpAddr::V4(listen_ip), options.port))
        .await
        .map_err(|error| {
            format!(
                "failed to listen on {}:{}: {error}",
                options.listen_address, options.port
            )
        })?;
    let port = listener
        .local_addr()
        .map_err(|error| format!("failed to read listener address: {error}"))?
        .port();

    let (shutdown_tx, shutdown_rx) = watch::channel(None);
    let room = Room::new(
        RoomOptions {
            code: options.code,
            advertised_host: options.advertised_host.to_ascii_lowercase(),
            advertised_port: options.advertised_port,
            actual_port: port,
            persistent: options.persistent,
            trust_proxy: options.trust_proxy,
            authority: authority_enabled,
            join_limit: options.join_limit,
            max_players: room_max_players,
            idle_timeout,
            logging: logging.clone(),
            log: options.log,
        },
        shutdown_tx,
    )?;
    let logger = Logger::new(options.services.config.clone(), logging, options.log);
    let app = Arc::new(App {
        room: room.clone(),
        authority,
        moderation: options.services.moderation,
        audit: options.services.audit,
        config: options.services.config.clone(),
        trusted_proxies,
        legacy_trust_proxy: options.trust_proxy && options.services.config.is_none(),
        join_limiter: JoinLimiter::default(),
        capabilities_limiter: WindowLimiter::new(CAPABILITIES_PER_IP, CAPABILITIES_WINDOW),
        logger,
    });
    let router = Router::new().fallback(handle_request).with_state(app);
    let connections = Arc::new(ConnectionLimiter::default());
    let task = tokio::spawn(run_accept_loop(
        listener,
        tls_acceptor,
        router,
        room.clone(),
        connections,
        options.services.config,
        limits_fallback,
        shutdown_rx,
    ));
    Ok(ServerHandle { port, room, task })
}

fn read_config(config: &Option<Arc<RwLock<Config>>>) -> Option<Config> {
    config
        .as_ref()
        .and_then(|lock| lock.read().ok().map(|value| value.clone()))
}

fn parse_trusted_proxies(raw: &[String]) -> Vec<Ipv4Cidr> {
    raw.iter()
        .filter_map(|value| Ipv4Cidr::parse(value).ok())
        .collect()
}

fn current_trusted(config: &Option<Arc<RwLock<Config>>>, fallback: &[Ipv4Cidr]) -> Vec<Ipv4Cidr> {
    if let Some(config) = read_config(config) {
        parse_trusted_proxies(&config.server.trusted_proxies)
    } else {
        fallback.to_vec()
    }
}

fn current_limits(config: &Option<Arc<RwLock<Config>>>, fallback: &LimitsConfig) -> LimitsConfig {
    read_config(config)
        .map(|config| config.limits)
        .unwrap_or_else(|| fallback.clone())
}

fn validate_listener(options: &ServerOptions) -> Result<(), String> {
    let address: Ipv4Addr = options.listen_address.parse().map_err(|_| {
        "room listener requires a private/loopback IPv4, or allowPublic for a public address"
            .to_string()
    })?;
    let kind = address_kind(address);
    if (address.is_unspecified() || kind == "public") && !options.allow_public {
        return Err(
            "room listener requires a private/loopback IPv4, or allowPublic for a public address"
                .to_string(),
        );
    }
    Ok(())
}

fn address_kind(address: Ipv4Addr) -> &'static str {
    let [a, b, ..] = address.octets();
    if a == 127 {
        "loopback"
    } else if a == 10 || (a == 172 && (16..=31).contains(&b)) || (a == 192 && b == 168) {
        "private"
    } else if a == 169 && b == 254 {
        "link-local"
    } else {
        "public"
    }
}

async fn run_accept_loop(
    listener: TcpListener,
    tls_acceptor: Option<tokio_rustls::TlsAcceptor>,
    router: Router,
    room: Arc<Room>,
    connections: Arc<ConnectionLimiter>,
    config: Option<Arc<RwLock<Config>>>,
    limits_fallback: LimitsConfig,
    mut shutdown_rx: watch::Receiver<Option<String>>,
) {
    let mut sweeper = tokio::time::interval(Duration::from_secs(5));
    sweeper.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        if shutdown_rx.borrow().is_some() {
            break;
        }
        tokio::select! {
            changed = shutdown_rx.changed() => {
                if changed.is_err() || shutdown_rx.borrow().is_some() {
                    break;
                }
            }
            _ = sweeper.tick() => {
                room.sweep_idle();
            }
            accepted = listener.accept() => {
                match accepted {
                    Ok((mut stream, peer)) => {
                        let limits = current_limits(&config, &limits_fallback);
                        let Some(guard) = connections.try_acquire(
                            peer.ip(),
                            limits.max_connections,
                            limits.max_connections_per_ip,
                        ) else {
                            if tls_acceptor.is_none() {
                                let response = format!(
                                    "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\nRetry-After: 5\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    CONNECTION_REJECT_BODY.len(),
                                    CONNECTION_REJECT_BODY
                                );
                                let _ = stream.write_all(response.as_bytes()).await;
                            }
                            continue;
                        };
                        let router = router.clone();
                        let tls = tls_acceptor.clone();
                        tokio::spawn(async move {
                            let _guard = guard;
                            let _ = stream.set_nodelay(true);
                            match tls {
                                Some(acceptor) => match acceptor.accept(stream).await {
                                    Ok(stream) => serve_connection(stream, peer, router).await,
                                    Err(_) => {}
                                },
                                None => serve_connection(stream, peer, router).await,
                            }
                        });
                    }
                    Err(error) => {
                        eprintln!("room listener error: {error}");
                        room.close("listener-error");
                        break;
                    }
                }
            }
        }
    }
    // 给正在写响应的连接一点时间；长轮询已经由 close() 用 410 唤醒。
    tokio::time::sleep(Duration::from_millis(25)).await;
}

async fn serve_connection<S>(stream: S, peer: SocketAddr, router: Router)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let service = tower::service_fn(move |mut request: Request<Incoming>| {
        let router = router.clone();
        async move {
            request.extensions_mut().insert(ConnectInfo(peer));
            let (parts, body) = request.into_parts();
            let request = Request::from_parts(parts, Body::new(body));
            let response = router
                .oneshot(request)
                .await
                .unwrap_or_else(|_: Infallible| {
                    json_response(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        &json!({ "ok": false, "reason": "server-error" }),
                    )
                });
            Ok::<_, Infallible>(response)
        }
    });
    let mut builder = http1::Builder::new();
    builder
        .timer(TokioTimer::new())
        .max_header_size(16 * 1024)
        .header_read_timeout(Duration::from_secs(20));
    let connection =
        builder.serve_connection(TokioIo::new(stream), TowerToHyperService::new(service));
    let _ = connection.await;
}

async fn handle_request(
    State(app): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request<Body>,
) -> Response {
    let trusted = current_trusted(&app.config, &app.trusted_proxies);
    let client = resolve_client(peer.ip(), request.headers(), &trusted);
    let path = request.uri().path().to_string();
    if client.invalid_forwarded && (path == "/v1/room/join" || path == "/v1/room/capabilities") {
        app.audit_proxy_header_invalid(&client);
    }
    if let Err(error) = check_envelope(&app, &request, peer.ip(), &trusted) {
        return error_response(error);
    }
    if request.uri().scheme().is_some() || request.uri().authority().is_some() {
        return error_response(ApiError::new(404, "not-found"));
    }
    if request.method() == Method::GET && path == "/v1/room/capabilities" {
        return capabilities(&app, &client).await;
    }
    if request.method() != Method::POST {
        return error_response(ApiError::new(404, "not-found"));
    }
    match path.as_str() {
        "/v1/room/join" => join(app, peer, client, request).await,
        "/v1/room/state" => state(app, client, request).await,
        "/v1/room/update" => update(app, client, request).await,
        "/v1/room/care" => care(app, client, request).await,
        "/v1/room/care-result" => care_result(app, client, request).await,
        "/v1/room/game" => game(app, client, request).await,
        "/v1/room/leave" => leave(app, client, request).await,
        _ => error_response(ApiError::new(404, "not-found")),
    }
}

fn trusted_peer(app: &App, peer: IpAddr, trusted: &[Ipv4Cidr]) -> bool {
    if !trusted.is_empty() {
        crate::net::trusted_contains(trusted, peer)
    } else {
        app.legacy_trust_proxy
    }
}

fn check_envelope(
    app: &App,
    request: &Request<Body>,
    peer: IpAddr,
    trusted: &[Ipv4Cidr],
) -> Result<(), ApiError> {
    if app.room.is_closing() {
        return Err(ApiError::new(503, "room-closed"));
    }
    let headers = request.headers();
    let host_count = headers.get_all(header::HOST).iter().count();
    let origin_count = headers.get_all(header::ORIGIN).iter().count();
    let forwarded = forwarded_host(headers, trusted_peer(app, peer, trusted))
        .map_err(|_| ApiError::new(403, "forbidden"))?;
    let host = match forwarded {
        Some(value) => value,
        None => headers
            .get(header::HOST)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_string(),
    };
    if host_count != 1 || !app.room.check_host(&host.to_ascii_lowercase()) || origin_count != 0 {
        return Err(ApiError::new(403, "forbidden"));
    }
    let raw = request.uri().to_string();
    if raw.contains('?') || raw.contains('#') {
        return Err(ApiError::new(400, "query-not-allowed"));
    }
    Ok(())
}

async fn capabilities(app: &Arc<App>, client: &ClientInfo) -> Response {
    if let Err(rejection) = app.capabilities_limiter.check(client.client_ipv4()) {
        app.record_rate_limit("capabilities", client, rejection);
        return error_response_retry(
            ApiError::new(429, "rate-limited"),
            rejection.retry_after_secs,
        );
    }
    json_response(
        StatusCode::OK,
        &json!({
            "ok": true,
            "protocol": 2,
            "features": ["identity", "moderation", "game", "care"],
        }),
    )
}

async fn join(
    app: Arc<App>,
    peer: SocketAddr,
    client: ClientInfo,
    request: Request<Body>,
) -> Response {
    if app
        .moderation
        .as_ref()
        .is_some_and(|store| store.is_ip_banned(client.client_ip))
    {
        app.record_join_failure(
            &client,
            &JoinIdentity::default(),
            "banned-ip",
            Some("ip-ban"),
        );
        return error_response(ApiError::new(403, "banned-ip"));
    }

    let legacy = app.config.is_none();
    if legacy {
        if let Err(error) = app.room.check_join_rate(&peer.ip().to_string()) {
            app.record_rate_limit(
                "join",
                &client,
                LimitRejection {
                    retry_after_secs: 60,
                },
            );
            return error_response_retry(error, 60);
        }
    } else {
        let limits = current_limits(&app.config, &LimitsConfig::default());
        let params = JoinLimitParams::from(&limits);
        if let Err(rejection) = app.join_limiter.begin(client.client_ipv4(), params) {
            app.record_rate_limit("join", &client, rejection);
            return error_response_retry(
                ApiError::new(429, "rate-limited"),
                rejection.retry_after_secs,
            );
        }
    }

    let response = join_after_limit(&app, &client, request).await;
    if !legacy {
        let limits = current_limits(&app.config, &LimitsConfig::default());
        let params = JoinLimitParams::from(&limits);
        if response.status().is_success() {
            app.join_limiter.record_success(client.client_ipv4());
        } else {
            app.join_limiter
                .record_failure(client.client_ipv4(), params);
        }
    }
    response
}

async fn join_after_limit(app: &Arc<App>, client: &ClientInfo, request: Request<Body>) -> Response {
    let input = match read_json(request).await {
        Ok(input) => input,
        Err(error) => {
            app.record_join_failure(client, &JoinIdentity::default(), error.reason, None);
            return error_response(error);
        }
    };
    if !allowed_keys(&input, &["clientId", "code", "profile", "identity"])
        || input.get("clientId").is_none()
        || input.get("code").is_none()
        || input.get("profile").is_none()
    {
        app.record_join_failure(client, &JoinIdentity::default(), "join-shape-invalid", None);
        return error_response(ApiError::new(400, "join-shape-invalid"));
    }
    let identity = match parse_identity(input.get("identity")) {
        Ok(identity) => identity,
        Err(IdentityError::Invalid) => {
            app.record_join_failure(client, &JoinIdentity::default(), "identity-invalid", None);
            return error_response(ApiError::new(400, "identity-invalid"));
        }
    };
    let client_id = match normalize_client_id(input.get("clientId").unwrap_or(&Value::Null)) {
        Some(client_id) => client_id,
        None => {
            app.record_join_failure(client, &identity, "client-id-invalid", None);
            return error_response(ApiError::new(400, "client-id-invalid"));
        }
    };
    let code = match input.get("code") {
        Some(Value::String(code)) => code.clone(),
        _ => {
            app.record_join_failure(client, &identity, "room-code-invalid", None);
            return error_response(ApiError::new(401, "room-code-invalid"));
        }
    };
    let profile = input.get("profile").unwrap_or(&Value::Null);

    let (mode, whitelist_match) = app.moderation_policy();
    if let Some(moderation) = &app.moderation {
        let decision =
            moderation.check_join(mode, whitelist_match, Some(client.client_ip), &identity);
        if let JoinDecision::Reject(reason) = decision {
            let (status, text) = join_reject_response(reason);
            app.record_join_failure(client, &identity, text, Some(reason.as_str()));
            let mut body = json!({ "ok": false, "reason": text });
            if reason == JoinRejectReason::NotWhitelisted {
                if let Some(hint) = app.identity_hint(&identity) {
                    body["identityHint"] = hint;
                }
            }
            return json_response(StatusCode::from_u16(status).unwrap(), &body);
        }
    }

    let identity_for_audit = identity.clone();
    match app.room.join_with_identity(
        client_id,
        &code,
        profile,
        identity,
        Some(client.client_ip),
        Some(client.peer_ip),
    ) {
        Ok(result) => {
            app.record_join_success(client, &identity_for_audit, &result.player_id);
            let mut body = match result.body {
                Value::Object(map) => map,
                _ => Map::new(),
            };
            body.insert("ok".to_string(), Value::Bool(true));
            body.insert("token".to_string(), Value::String(result.token));
            body.insert("playerId".to_string(), Value::String(result.player_id));
            json_response(StatusCode::OK, &Value::Object(body))
        }
        Err(error) => {
            app.record_join_failure(client, &identity_for_audit, error.reason, None);
            error_response(error)
        }
    }
}

fn join_reject_response(reason: JoinRejectReason) -> (u16, &'static str) {
    match reason {
        JoinRejectReason::BannedIp => (403, "banned-ip"),
        JoinRejectReason::BannedPlayer => (403, "banned-player"),
        JoinRejectReason::BannedMachine => (403, "banned-machine"),
        JoinRejectReason::NotWhitelisted => (403, "not-whitelisted"),
        // 老客户端没有 signed 身份：白名单要求 playerKey 时提示升级，而不是裸 403。
        JoinRejectReason::IdentityRequired => (403, "version-too-old"),
    }
}

async fn state(app: Arc<App>, client: ClientInfo, request: Request<Body>) -> Response {
    let player_id = match authenticate_player(&app, &request, &client) {
        Ok(player_id) => player_id,
        Err(response) => return response,
    };
    let input = match read_json(request).await {
        Ok(input) => input,
        Err(error) => return error_response(error),
    };
    if !exact_keys(&input, &["since"]) {
        return error_response(ApiError::new(400, "state-shape-invalid"));
    }
    let Some(since) = json_safe_integer(input.get("since").unwrap_or(&Value::Null)) else {
        return error_response(ApiError::new(400, "state-shape-invalid"));
    };
    match app.room.state(&player_id, since).await {
        Ok(StateOutcome::Body(body)) => json_response(StatusCode::OK, &body),
        Ok(StateOutcome::Closed(reason)) => {
            json_response(StatusCode::GONE, &json!({ "ok": false, "reason": reason }))
        }
        Err(error) => error_response(error),
    }
}

async fn update(app: Arc<App>, client: ClientInfo, request: Request<Body>) -> Response {
    let player_id = match authenticate_player(&app, &request, &client) {
        Ok(player_id) => player_id,
        Err(response) => return response,
    };
    let input = match read_json(request).await {
        Ok(input) => input,
        Err(error) => return error_response(error),
    };
    match app.room.update(&player_id, &input) {
        Ok(body) => json_response(StatusCode::OK, &body),
        Err(error) => error_response(error),
    }
}

async fn care(app: Arc<App>, client: ClientInfo, request: Request<Body>) -> Response {
    let player_id = match authenticate_player(&app, &request, &client) {
        Ok(player_id) => player_id,
        Err(response) => return response,
    };
    let input = match read_json(request).await {
        Ok(input) => input,
        Err(error) => return error_response(error),
    };
    match app.room.care(&player_id, &input) {
        Ok(body) => json_response(StatusCode::OK, &body),
        Err(error) => error_response(error),
    }
}

async fn care_result(app: Arc<App>, client: ClientInfo, request: Request<Body>) -> Response {
    let player_id = match authenticate_player(&app, &request, &client) {
        Ok(player_id) => player_id,
        Err(response) => return response,
    };
    let input = match read_json(request).await {
        Ok(input) => input,
        Err(error) => return error_response(error),
    };
    match app.room.care_result(&player_id, &input) {
        Ok(body) => json_response(StatusCode::OK, &body),
        Err(error) => error_response(error),
    }
}

async fn game(app: Arc<App>, client: ClientInfo, request: Request<Body>) -> Response {
    let player_id = match authenticate_player(&app, &request, &client) {
        Ok(player_id) => player_id,
        Err(response) => return response,
    };
    let input = match read_json(request).await {
        Ok(input) => input,
        Err(error) => return error_response(error),
    };
    let Some(authority) = app.authority.clone() else {
        return match app.room.game(&player_id, &input) {
            Ok(body) => json_response(StatusCode::OK, &body),
            Err(error) => error_response(error),
        };
    };
    let action = match app.room.check_game(&player_id, &input) {
        Ok(Some(action)) => action,
        Ok(None) => {
            let version = app.room.snapshot()["version"].clone();
            return json_response(
                StatusCode::OK,
                &json!({ "ok": true, "duplicate": true, "version": version }),
            );
        }
        Err(error) => return error_response(error),
    };
    let payload = json!({
        "room": app.room.code(),
        "from": player_id,
        "owner": app.room.is_owner(&player_id),
        "seq": action.seq,
        "ext": action.ext.clone(),
        "op": action.op.clone(),
        "data": action.data.clone(),
    });
    let response = authority
        .client
        .post(&authority.url)
        .header("x-room-authority", &authority.secret)
        .json(&payload)
        .send()
        .await;
    let body = match response {
        Ok(response) if response.status().is_success() => match response.json::<Value>().await {
            Ok(body) => body,
            Err(_) => return error_response(ApiError::new(502, "authority-bad-response")),
        },
        Ok(_) => return error_response(ApiError::new(400, "authority-rejected")),
        Err(_) => return error_response(ApiError::new(502, "authority-unavailable")),
    };
    if body.get("ok") != Some(&Value::Bool(true)) {
        return error_response(ApiError::new(400, "authority-rejected"));
    }
    let events = body
        .get("events")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if events.len() > 16 {
        return error_response(ApiError::new(502, "authority-bad-response"));
    }
    match app.room.accept_seq(&player_id, action.seq) {
        Ok(true) => {}
        Ok(false) => {
            let version = app.room.snapshot()["version"].clone();
            return json_response(
                StatusCode::OK,
                &json!({ "ok": true, "duplicate": true, "version": version }),
            );
        }
        Err(error) => return error_response(error),
    }
    let mut last = json!({ "ok": true, "version": app.room.snapshot()["version"].clone() });
    for event in events {
        let from = event
            .get("from")
            .and_then(Value::as_str)
            .unwrap_or("authority");
        let ext = event
            .get("ext")
            .and_then(Value::as_str)
            .unwrap_or(&action.ext);
        let op = event.get("op").and_then(Value::as_str).unwrap_or("event");
        let data = event.get("data").cloned().unwrap_or_else(|| json!({}));
        match app.room.append_authority(from, ext, op, data) {
            Ok(value) => last = value,
            Err(error) => return error_response(error),
        }
    }
    json_response(StatusCode::OK, &last)
}

async fn leave(app: Arc<App>, client: ClientInfo, request: Request<Body>) -> Response {
    let player_id = match authenticate_player(&app, &request, &client) {
        Ok(player_id) => player_id,
        Err(response) => return response,
    };
    let input = match read_json(request).await {
        Ok(input) => input,
        Err(error) => return error_response(error),
    };
    if !exact_keys(&input, &[]) {
        return error_response(ApiError::new(400, "leave-shape-invalid"));
    }
    let info = app.room.player_info(&player_id);
    match app.room.leave(&player_id) {
        Ok(body) => {
            app.record_leave(&client, info.as_ref(), "ok");
            json_response(StatusCode::OK, &body)
        }
        Err(error) => {
            app.record_leave(&client, info.as_ref(), "fail");
            error_response(error)
        }
    }
}

fn authenticate_player(
    app: &Arc<App>,
    request: &Request<Body>,
    client: &ClientInfo,
) -> Result<String, Response> {
    let route = request.uri().path().to_string();
    let result = auth_token(request).and_then(|token| app.room.authenticate(&token));
    match result {
        Ok(player_id) => Ok(player_id),
        Err(error) => {
            app.record_auth_fail(client, &route, error.reason);
            Err(error_response(error))
        }
    }
}

fn auth_token(request: &Request<Body>) -> Result<String, ApiError> {
    let values: Vec<_> = request
        .headers()
        .get_all(header::AUTHORIZATION)
        .iter()
        .collect();
    if values.len() != 1 {
        return Err(ApiError::new(401, "unauthorized"));
    }
    let Ok(value) = values[0].to_str() else {
        return Err(ApiError::new(401, "unauthorized"));
    };
    let Some(token) = value.strip_prefix("Bearer ") else {
        return Err(ApiError::new(401, "unauthorized"));
    };
    if token.len() != 64
        || !token
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(ApiError::new(401, "unauthorized"));
    }
    Ok(token.to_string())
}

async fn read_json(request: Request<Body>) -> Result<Value, ApiError> {
    let content_types = request
        .headers()
        .get_all(header::CONTENT_TYPE)
        .iter()
        .count();
    if content_types != 1 {
        return Err(ApiError::new(415, "json-required"));
    }
    let content_type = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    if !json_content_type(content_type) {
        return Err(ApiError::new(415, "json-required"));
    }
    // 和 Node 的 server.requestTimeout 对齐：慢速滴 body 不能在公网无限占连接。
    let bytes = tokio::time::timeout(
        Duration::from_secs(20),
        to_bytes(request.into_body(), ROOM_MAX_BODY),
    )
    .await
    .map_err(|_| ApiError::new(408, "request-timeout"))?
    .map_err(|_| ApiError::new(413, "body-too-large"))?;
    let text = String::from_utf8_lossy(&bytes);
    let value: Value =
        serde_json::from_str(&text).map_err(|_| ApiError::new(400, "invalid-json"))?;
    if !value.is_object() {
        return Err(ApiError::new(400, "invalid-json"));
    }
    Ok(value)
}

fn json_content_type(value: &str) -> bool {
    let lowered = value.trim().to_ascii_lowercase();
    if lowered == "application/json" {
        return true;
    }
    let Some(rest) = lowered.strip_prefix("application/json") else {
        return false;
    };
    let rest = rest.trim_start_matches(char::is_whitespace);
    let Some(rest) = rest.strip_prefix(';') else {
        return false;
    };
    rest.trim_start_matches(char::is_whitespace) == "charset=utf-8"
}

fn json_response(status: StatusCode, value: &Value) -> Response {
    let body = serde_json::to_vec(value)
        .unwrap_or_else(|_| br#"{"ok":false,"reason":"server-error"}"#.to_vec());
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-content-type-options", "nosniff")
        .body(Body::from(body))
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

fn error_response(error: ApiError) -> Response {
    json_response(
        StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        &json!({ "ok": false, "reason": error.reason }),
    )
}

fn error_response_retry(error: ApiError, retry_after_secs: u64) -> Response {
    let mut response = error_response(error);
    if let Ok(value) = HeaderValue::from_str(&retry_after_secs.max(1).to_string()) {
        response.headers_mut().insert(header::RETRY_AFTER, value);
    }
    response
}

impl App {
    fn moderation_policy(&self) -> (WhitelistMode, WhitelistMatch) {
        if let Some(config) = read_config(&self.config) {
            (
                config.moderation.whitelist,
                config.moderation.whitelist_match,
            )
        } else {
            (WhitelistMode::Off, WhitelistMatch::Machine)
        }
    }

    fn identity_hint(&self, identity: &JoinIdentity) -> Option<Value> {
        let expose = read_config(&self.config)
            .map(|config| config.moderation.expose_identity_hint)
            .unwrap_or(true);
        if !expose {
            return None;
        }
        let mut hint = Map::new();
        if let Some(machine_code) = &identity.machine_code {
            hint.insert(
                "machineCode".to_string(),
                Value::String(machine_code.clone()),
            );
        }
        if let Some(pig_id) = &identity.pig_id {
            hint.insert("pigId".to_string(), Value::String(pig_id.clone()));
        }
        if hint.is_empty() {
            None
        } else {
            Some(Value::Object(hint))
        }
    }

    fn record_join_success(&self, client: &ClientInfo, identity: &JoinIdentity, player_id: &str) {
        if let Some(audit) = &self.audit {
            let mut fields = join_audit_fields(client, identity);
            fields.insert("playerId".to_string(), Value::String(player_id.to_string()));
            let _ = audit.record_join("ok", Value::Object(fields));
        }
        self.logger.log(
            LogLevel::Info,
            "room_join",
            json!({
                "playerId": player_id,
                "clientIp": client.client_ip.to_string(),
                "peerIp": client.peer_ip.to_string(),
            }),
        );
    }

    fn record_join_failure(
        &self,
        client: &ClientInfo,
        identity: &JoinIdentity,
        reason: &str,
        internal_reason: Option<&str>,
    ) {
        if let Some(audit) = &self.audit {
            let mut fields = join_audit_fields(client, identity);
            fields.insert("reason".to_string(), Value::String(reason.to_string()));
            if let Some(internal) = internal_reason {
                fields.insert("matched".to_string(), Value::String(internal.to_string()));
            }
            let _ = audit.record_join("fail", Value::Object(fields));
        }
        self.logger.log(
            LogLevel::Warn,
            "room_join_failed",
            json!({
                "reason": reason,
                "clientIp": client.client_ip.to_string(),
                "peerIp": client.peer_ip.to_string(),
            }),
        );
    }

    fn record_leave(
        &self,
        client: &ClientInfo,
        info: Option<&crate::room::PlayerInfo>,
        result: &str,
    ) {
        if let Some(audit) = &self.audit {
            let mut fields = json!({
                "clientIp": client.client_ip.to_string(),
                "peerIp": client.peer_ip.to_string(),
            });
            if let Some(info) = info {
                fields["playerId"] = Value::String(info.id.clone());
                fields["machineCode"] = info
                    .identity
                    .machine_code
                    .clone()
                    .map(Value::String)
                    .unwrap_or(Value::Null);
                fields["pigId"] = info
                    .identity
                    .pig_id
                    .clone()
                    .map(Value::String)
                    .unwrap_or(Value::Null);
            }
            let _ = audit.record_leave(result, fields);
        }
        self.logger.log(
            LogLevel::Info,
            "room_leave",
            json!({
                "playerId": info.map(|info| info.id.clone()),
                "clientIp": client.client_ip.to_string(),
                "result": result,
            }),
        );
    }

    fn record_auth_fail(&self, client: &ClientInfo, route: &str, reason: &str) {
        if let Some(audit) = &self.audit {
            let _ = audit.record_auth_fail(json!({
                "route": route,
                "reason": reason,
                "clientIp": client.client_ip.to_string(),
                "peerIp": client.peer_ip.to_string(),
            }));
        }
        self.logger.log(
            LogLevel::Warn,
            "auth_failed",
            json!({
                "route": route,
                "reason": reason,
                "clientIp": client.client_ip.to_string(),
                "peerIp": client.peer_ip.to_string(),
            }),
        );
    }

    fn record_rate_limit(&self, scope: &str, client: &ClientInfo, rejection: LimitRejection) {
        if let Some(audit) = &self.audit {
            let _ = audit.record_rate_limit(json!({
                "scope": scope,
                "retryAfter": rejection.retry_after_secs,
                "clientIp": client.client_ip.to_string(),
                "peerIp": client.peer_ip.to_string(),
            }));
        }
        self.logger.log(
            LogLevel::Warn,
            "rate_limited",
            json!({
                "scope": scope,
                "retryAfter": rejection.retry_after_secs,
                "clientIp": client.client_ip.to_string(),
                "peerIp": client.peer_ip.to_string(),
            }),
        );
    }

    fn audit_proxy_header_invalid(&self, client: &ClientInfo) {
        if let Some(audit) = &self.audit {
            let _ = audit.write(
                events::PROXY_HEADER_INVALID,
                "fail",
                json!({
                    "clientIp": client.client_ip.to_string(),
                    "peerIp": client.peer_ip.to_string(),
                }),
            );
        }
        self.logger.log(
            LogLevel::Debug,
            "proxy_header_invalid",
            json!({
                "clientIp": client.client_ip.to_string(),
                "peerIp": client.peer_ip.to_string(),
            }),
        );
    }
}

fn join_audit_fields(client: &ClientInfo, identity: &JoinIdentity) -> Map<String, Value> {
    let mut fields = match identity_fields(identity) {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    fields.insert(
        "clientIp".to_string(),
        Value::String(client.client_ip.to_string()),
    );
    fields.insert(
        "peerIp".to_string(),
        Value::String(client.peer_ip.to_string()),
    );
    fields
}

// ---------------------------------------------------------------------------
// admin → room 的真实接线
// ---------------------------------------------------------------------------

pub struct RoomAdmin {
    room: Arc<Room>,
    audit: Option<Arc<AuditLog>>,
}

impl RoomAdmin {
    pub fn new(room: Arc<Room>, audit: Option<Arc<AuditLog>>) -> Self {
        Self { room, audit }
    }
}

impl AdminRoom for RoomAdmin {
    fn status(&self) -> RoomStatus {
        RoomStatus {
            code: Some(format_room_code(self.room.code())),
            persistent: self.room.persistent(),
            players: self.room.player_count(),
            max_players: self.room.max_players(),
            closing: self.room.is_closing(),
        }
    }

    fn players(&self) -> Vec<PlayerRecord> {
        self.room
            .player_views()
            .into_iter()
            .map(|player| PlayerRecord {
                player_id: Some(player.id),
                name: Some(player.name),
                player_key: player.identity.player_key,
                machine_code: player.identity.machine_code,
                pig_id: player.identity.pig_id,
                install_id: player.identity.install_id,
                client_ip: player.client_ip.map(|ip| ip.to_string()),
                joined_at: Some(format_timestamp(player.joined_at)),
            })
            .collect()
    }

    fn kick(&self, target: &KickTarget, reason: Option<&str>) -> Result<KickOutcome, AdminFailure> {
        let filter = KickFilter {
            player_id: target.player_id.clone(),
            player_key: target.player_key.clone(),
            machine_code: target.machine_code.clone(),
            pig_id: target.pig_id.clone(),
            install_id: target.install_id.clone(),
            client_ip: target.client_ip.clone(),
        };
        let poll_reason = if reason == Some("banned") {
            "banned"
        } else {
            "kicked"
        };
        let report = self.room.kick(&filter, poll_reason);
        if let Some(audit) = &self.audit {
            for player in &report.removed {
                let _ = audit.record_leave(
                    poll_reason,
                    json!({
                        "playerId": player.id,
                        "machineCode": player.identity.machine_code,
                        "pigId": player.identity.pig_id,
                        "clientIp": player.client_ip.map(|ip| ip.to_string()),
                        "peerIp": player.peer_ip.map(|ip| ip.to_string()),
                    }),
                );
            }
        }
        Ok(KickOutcome {
            matched: report.matched,
            already_left: report.already_left,
        })
    }
}

#[derive(Clone)]
struct Logger {
    config: Option<Arc<RwLock<Config>>>,
    fallback: LoggingConfig,
    enabled: bool,
}

impl Logger {
    fn new(config: Option<Arc<RwLock<Config>>>, fallback: LoggingConfig, enabled: bool) -> Self {
        Self {
            config,
            fallback,
            enabled,
        }
    }

    fn log(&self, level: LogLevel, event: &str, fields: Value) {
        if !self.enabled {
            return;
        }
        let logging = read_config(&self.config)
            .map(|config| config.logging)
            .unwrap_or_else(|| self.fallback.clone());
        if !log_level_allows(logging.level, level) {
            return;
        }
        let mut map = match fields {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        if !logging.log_client_ip {
            map.remove("clientIp");
            map.remove("peerIp");
        }
        map.insert("ts".to_string(), Value::String(iso8601_now()));
        map.insert(
            "level".to_string(),
            Value::String(log_level_text(level).to_string()),
        );
        map.insert("event".to_string(), Value::String(event.to_string()));
        let value = Value::Object(map);
        match logging.format {
            LogFormat::Json => {
                let line = serde_json::to_string(&value).unwrap_or_else(|_| "{}".to_string());
                if level_rank(level) >= level_rank(LogLevel::Warn) {
                    eprintln!("{line}");
                } else {
                    println!("{line}");
                }
            }
            LogFormat::Text => {
                let mut text = format!("{} [{}] {}", iso8601_now(), log_level_text(level), event);
                if let Value::Object(map) = value {
                    for (key, item) in map {
                        if key == "ts" || key == "level" || key == "event" {
                            continue;
                        }
                        text.push(' ');
                        text.push_str(&key);
                        text.push('=');
                        text.push_str(&match item {
                            Value::String(value) => value,
                            other => other.to_string(),
                        });
                    }
                }
                if level_rank(level) >= level_rank(LogLevel::Warn) {
                    eprintln!("{text}");
                } else {
                    println!("{text}");
                }
            }
        }
    }
}

fn level_rank(level: LogLevel) -> u8 {
    match level {
        LogLevel::Debug => 0,
        LogLevel::Info => 1,
        LogLevel::Warn => 2,
        LogLevel::Error => 3,
    }
}

fn log_level_allows(configured: LogLevel, event: LogLevel) -> bool {
    level_rank(event) >= level_rank(configured)
}

fn log_level_text(level: LogLevel) -> &'static str {
    match level {
        LogLevel::Debug => "debug",
        LogLevel::Info => "info",
        LogLevel::Warn => "warn",
        LogLevel::Error => "error",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_type_matches_node_regex() {
        for value in [
            "application/json",
            "APPLICATION/JSON",
            "application/json; charset=utf-8",
            "application/json;charset=utf-8",
            "application/json ; charset=utf-8",
        ] {
            assert!(json_content_type(value), "{value}");
        }
        for value in [
            "",
            "text/plain",
            "application/json;",
            "application/json; charset=latin1",
            "application/json; charset=utf-8; x=1",
        ] {
            assert!(!json_content_type(value), "{value}");
        }
    }

    #[test]
    fn logging_levels_are_ordered() {
        assert!(log_level_allows(LogLevel::Debug, LogLevel::Info));
        assert!(log_level_allows(LogLevel::Info, LogLevel::Info));
        assert!(!log_level_allows(LogLevel::Warn, LogLevel::Info));
        assert!(log_level_allows(LogLevel::Warn, LogLevel::Error));
        assert!(!log_level_allows(LogLevel::Error, LogLevel::Warn));
    }

    #[test]
    fn address_kinds_match_node() {
        assert_eq!(address_kind(Ipv4Addr::new(127, 0, 0, 1)), "loopback");
        assert_eq!(address_kind(Ipv4Addr::new(10, 1, 2, 3)), "private");
        assert_eq!(address_kind(Ipv4Addr::new(172, 16, 0, 1)), "private");
        assert_eq!(address_kind(Ipv4Addr::new(172, 32, 0, 1)), "public");
        assert_eq!(address_kind(Ipv4Addr::new(192, 168, 1, 1)), "private");
        assert_eq!(address_kind(Ipv4Addr::new(169, 254, 1, 1)), "link-local");
        assert_eq!(address_kind(Ipv4Addr::new(8, 8, 8, 8)), "public");
    }
}
