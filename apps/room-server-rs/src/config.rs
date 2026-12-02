//! 配置层：TOML + `DSH_PIGGY_*` 环境变量 + CLI 覆盖。
//!
//! 优先级固定为 **CLI > 环境变量 > 配置文件 > 默认值**。
//! 未知 TOML 字段直接拒绝，避免拼写错误静默生效。

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::cli::{
    parse_public_url, CliOverrides, DEFAULT_ADMIN_SOCKET, DEFAULT_LISTEN, DEFAULT_PORT,
};
use crate::moderation::Ipv4Cidr;
use crate::room_code::normalize_room_code;

pub const CONFIG_ENV: &str = "DSH_PIGGY_CONFIG";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub server: ServerConfig,
    pub room: RoomConfig,
    pub tls: TlsConfig,
    pub moderation: ModerationConfig,
    pub limits: LimitsConfig,
    pub admin: AdminConfig,
    pub authority: AuthorityConfig,
    pub logging: LoggingConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            server: ServerConfig::default(),
            room: RoomConfig::default(),
            tls: TlsConfig::default(),
            moderation: ModerationConfig::default(),
            limits: LimitsConfig::default(),
            admin: AdminConfig::default(),
            authority: AuthorityConfig::default(),
            logging: LoggingConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ServerConfig {
    pub listen: String,
    pub port: u16,
    pub public_url: String,
    pub allow_public: bool,
    pub insecure_http: bool,
    pub trusted_proxies: Vec<String>,
    pub shutdown_grace_secs: u64,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            listen: DEFAULT_LISTEN.to_string(),
            port: DEFAULT_PORT,
            public_url: String::new(),
            allow_public: false,
            insecure_http: false,
            trusted_proxies: Vec::new(),
            shutdown_grace_secs: 10,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct RoomConfig {
    pub code: String,
    pub persistent: bool,
    pub max_players: usize,
    pub idle_timeout_secs: u64,
    pub state_persist: bool,
}

impl Default for RoomConfig {
    fn default() -> Self {
        Self {
            code: String::new(),
            persistent: true,
            max_players: crate::protocol::ROOM_MAX_PLAYERS,
            idle_timeout_secs: 45,
            state_persist: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default, deny_unknown_fields)]
pub struct TlsConfig {
    pub cert: String,
    pub key: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum WhitelistMode {
    Off,
    Enforce,
}

impl Default for WhitelistMode {
    fn default() -> Self {
        Self::Off
    }
}

impl std::str::FromStr for WhitelistMode {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" => Ok(Self::Off),
            "enforce" => Ok(Self::Enforce),
            _ => Err("必须是 off 或 enforce".to_string()),
        }
    }
}

impl fmt::Display for WhitelistMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Off => "off",
            Self::Enforce => "enforce",
        })
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum IdentityMode {
    Soft,
    Signed,
}

impl Default for IdentityMode {
    fn default() -> Self {
        Self::Soft
    }
}

impl std::str::FromStr for IdentityMode {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "soft" => Ok(Self::Soft),
            "signed" => Ok(Self::Signed),
            _ => Err("必须是 soft 或 signed".to_string()),
        }
    }
}

impl fmt::Display for IdentityMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Soft => "soft",
            Self::Signed => "signed",
        })
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum WhitelistMatch {
    Player,
    Machine,
    Any,
}

impl Default for WhitelistMatch {
    fn default() -> Self {
        Self::Machine
    }
}

impl std::str::FromStr for WhitelistMatch {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "player" => Ok(Self::Player),
            "machine" => Ok(Self::Machine),
            "any" => Ok(Self::Any),
            _ => Err("必须是 player、machine 或 any".to_string()),
        }
    }
}

impl fmt::Display for WhitelistMatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Player => "player",
            Self::Machine => "machine",
            Self::Any => "any",
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ModerationConfig {
    pub data_dir: String,
    pub whitelist: WhitelistMode,
    pub identity: IdentityMode,
    pub whitelist_match: WhitelistMatch,
    pub revalidate_on_reload: bool,
    pub ban_message: String,
    pub expose_identity_hint: bool,
    pub allow_empty_whitelist: bool,
}

impl Default for ModerationConfig {
    fn default() -> Self {
        Self {
            data_dir: "/var/lib/dsh-piggy".to_string(),
            whitelist: WhitelistMode::Off,
            identity: IdentityMode::Soft,
            whitelist_match: WhitelistMatch::Machine,
            revalidate_on_reload: false,
            ban_message: "你已被房主封禁".to_string(),
            expose_identity_hint: true,
            allow_empty_whitelist: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct LimitsConfig {
    pub max_connections: usize,
    pub max_connections_per_ip: usize,
    pub join_per_ip_per_min: u32,
    pub join_global_per_min: u32,
    pub join_failures_before_backoff: u32,
    pub requests_per_second_per_player: u32,
    pub game_per_second_per_player: u32,
}

impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            max_connections: 256,
            max_connections_per_ip: 16,
            join_per_ip_per_min: 20,
            join_global_per_min: 120,
            join_failures_before_backoff: 10,
            requests_per_second_per_player: 30,
            game_per_second_per_player: 20,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct AdminConfig {
    pub socket: String,
    pub audit_log: String,
    pub audit_retention_days: u32,
    pub audit_max_bytes: u64,
    pub socket_mode: String,
    pub socket_group: String,
}

impl Default for AdminConfig {
    fn default() -> Self {
        Self {
            socket: DEFAULT_ADMIN_SOCKET.to_string(),
            audit_log: String::new(),
            audit_retention_days: 30,
            audit_max_bytes: 100 * 1024 * 1024,
            socket_mode: "0660".to_string(),
            socket_group: "dsh-piggy-admin".to_string(),
        }
    }
}

impl AdminConfig {
    /// 返回解析后的 socket 权限位；非法值在 `Config::validate` 阶段报错。
    pub fn socket_mode_bits(&self) -> Result<u32, String> {
        parse_socket_mode(&self.socket_mode)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct AuthorityConfig {
    pub url: String,
    pub secret_file: String,
    pub timeout_secs: u64,
}

impl Default for AuthorityConfig {
    fn default() -> Self {
        Self {
            url: String::new(),
            secret_file: String::new(),
            timeout_secs: 5,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
    Text,
    Json,
}

impl Default for LogFormat {
    fn default() -> Self {
        Self::Text
    }
}

impl std::str::FromStr for LogFormat {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "text" => Ok(Self::Text),
            "json" => Ok(Self::Json),
            _ => Err("必须是 text 或 json".to_string()),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

impl Default for LogLevel {
    fn default() -> Self {
        Self::Info
    }
}

impl std::str::FromStr for LogLevel {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "debug" => Ok(Self::Debug),
            "info" => Ok(Self::Info),
            "warn" | "warning" => Ok(Self::Warn),
            "error" => Ok(Self::Error),
            _ => Err("必须是 debug、info、warn 或 error".to_string()),
        }
    }
}

impl fmt::Display for LogLevel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct LoggingConfig {
    pub format: LogFormat,
    pub level: LogLevel,
    pub log_client_ip: bool,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            format: LogFormat::Text,
            level: LogLevel::Info,
            log_client_ip: true,
        }
    }
}

/// 配置来源。`env` 用显式 map 而不是直接读进程环境，方便测试优先级。
#[derive(Debug, Clone, Default)]
pub struct ConfigSources {
    pub cli: CliOverrides,
    pub env: BTreeMap<String, String>,
}

impl ConfigSources {
    pub fn from_process(cli: CliOverrides) -> Self {
        let env = std::env::vars()
            .filter(|(key, _)| key.starts_with("DSH_PIGGY_"))
            .collect();
        Self { cli, env }
    }
}

#[derive(Debug, Clone)]
pub struct LoadedConfig {
    pub config: Config,
    pub config_path: Option<PathBuf>,
    /// 是否启用审核/审计/admin。旧 CLI 无配置时保持 0.2 行为。
    pub management_plane: bool,
    /// 旧 `--authority-secret` 内联值；优先于 secret_file，仅用于兼容。
    pub authority_secret_inline: Option<String>,
}

impl LoadedConfig {
    pub fn authority_secret(&self) -> Result<Option<String>, String> {
        if self.config.authority.url.is_empty() {
            return Ok(None);
        }
        let secret = if let Some(inline) = &self.authority_secret_inline {
            inline.clone()
        } else {
            let path = &self.config.authority.secret_file;
            if path.is_empty() {
                return Err(
                    "authority.url 已配置，但 authority.secret_file 为空（或使用旧 --authority-secret）"
                        .to_string(),
                );
            }
            std::fs::read_to_string(path)
                .map_err(|error| format!("读取 authority.secret_file {path} 失败：{error}"))?
        };
        let secret = secret.trim().to_string();
        if secret.chars().count() < 16 {
            return Err("authority secret 至少需要 16 个字符".to_string());
        }
        Ok(Some(secret))
    }

    pub fn summary(&self) -> Value {
        json!({
            "ok": true,
            "configPath": self.config_path.as_ref().map(|path| path.display().to_string()),
            "managementPlane": self.management_plane,
            "config": self.config,
        })
    }
}

pub fn load(sources: &ConfigSources) -> Result<LoadedConfig, String> {
    let config_path = resolve_config_path(sources);
    let mut config = Config::default();
    if let Some(path) = &config_path {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("读取配置文件 {} 失败：{error}", path.display()))?;
        config = toml::from_str(&text)
            .map_err(|error| format!("配置文件 {} 解析失败：{error}", path.display()))?;
    }

    apply_env(&mut config, &sources.env)?;
    apply_cli(&mut config, &sources.cli)?;
    config.normalize();
    config.validate_with(
        sources.cli.trust_proxy.unwrap_or(false),
        sources.cli.authority_secret.is_some(),
    )?;

    let management_plane = config_path.is_some()
        || sources.env.keys().any(|key| {
            key.starts_with("DSH_PIGGY_ADMIN_") || key.starts_with("DSH_PIGGY_MODERATION_")
        })
        || sources.cli.admin_socket.is_some()
        || sources.cli.data_dir.is_some()
        || sources.cli.whitelist.is_some();

    Ok(LoadedConfig {
        config,
        config_path,
        management_plane,
        authority_secret_inline: sources.cli.authority_secret.clone(),
    })
}

fn resolve_config_path(sources: &ConfigSources) -> Option<PathBuf> {
    sources
        .cli
        .config
        .as_ref()
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            sources
                .env
                .get(CONFIG_ENV)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        })
}

impl Config {
    /// 派生默认路径：`admin.audit_log` 为空时放到 data_dir 下。
    pub fn normalize(&mut self) {
        if self.admin.audit_log.trim().is_empty() {
            self.admin.audit_log = Path::new(&self.moderation.data_dir)
                .join("audit.log")
                .display()
                .to_string();
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        self.validate_with(false, false)
    }

    fn validate_with(
        &self,
        legacy_trust_proxy: bool,
        has_inline_authority_secret: bool,
    ) -> Result<(), String> {
        let mut errors = Vec::new();

        if self.server.listen.trim().is_empty() {
            errors.push("server.listen 不能为空".to_string());
        } else if self.server.listen != "localhost"
            && self.server.listen.parse::<std::net::Ipv4Addr>().is_err()
        {
            errors.push(format!(
                "server.listen 必须是 IPv4 地址（MVP 不支持 IPv6）：{}",
                self.server.listen
            ));
        }

        let public_url = match parse_public_url(&self.server.public_url) {
            Ok(value) => value,
            Err(error) => {
                errors.push(format!("server.public_url: {error}"));
                None
            }
        };

        let listen_all = self.server.listen == "0.0.0.0";
        let listen_loopback = matches!(self.server.listen.as_str(), "127.0.0.1" | "localhost");

        if listen_all && public_url.is_none() {
            errors.push("server.listen=0.0.0.0 时必须配置 server.public_url".to_string());
        }
        if listen_all && !self.server.allow_public {
            errors.push(
                "server.listen=0.0.0.0 是公网暴露，必须显式 server.allow_public=true".to_string(),
            );
        }
        if legacy_trust_proxy && !listen_loopback {
            errors.push(
                "--trust-proxy 旧别名只允许在回环监听时使用；请改用 --trusted-proxies / server.trusted_proxies"
                    .to_string(),
            );
        }
        if self.server.trusted_proxies.len() > 32 {
            errors.push("server.trusted_proxies 最多 32 条".to_string());
        }
        for (index, raw) in self.server.trusted_proxies.iter().enumerate() {
            match Ipv4Cidr::parse(raw) {
                Ok(cidr) if cidr.prefix() == 0 => {
                    errors.push(format!("server.trusted_proxies[{index}] 不能是 0.0.0.0/0"))
                }
                Ok(_) => {}
                Err(error) => errors.push(format!("server.trusted_proxies[{index}]: {error}")),
            }
        }

        if let Some(url) = &public_url {
            if url.protocol == "http"
                && (self.server.allow_public || !listen_loopback)
                && !self.server.insecure_http
            {
                errors.push(
                    "公网 http:// 必须在配置里显式 insecure_http=true（仅建议测试）".to_string(),
                );
            }
            if url.protocol == "https"
                && self.tls.cert.is_empty()
                && !listen_loopback
                && self.server.trusted_proxies.is_empty()
            {
                errors.push(
                    "HTTPS 公网地址没有 TLS 证书时，只能监听 127.0.0.1 交给反向代理；容器内监听 0.0.0.0 时请配置 server.trusted_proxies"
                        .to_string(),
                );
            }
            if url.protocol == "http" && !self.tls.cert.is_empty() {
                errors.push("HTTP 公网地址不能同时配 TLS 证书".to_string());
            }
        }

        if self.tls.cert.is_empty() != self.tls.key.is_empty() {
            errors.push("tls.cert 和 tls.key 必须一起提供".to_string());
        }
        if self.server.shutdown_grace_secs > 300 {
            errors.push("server.shutdown_grace_secs 不能超过 300".to_string());
        }

        if !self.room.code.is_empty() && normalize_room_code(&self.room.code).is_none() {
            errors.push(format!(
                "room.code 无效，应为 4 位（例如 7K2M）：{}",
                self.room.code
            ));
        }
        if self.room.max_players == 0 || self.room.max_players > crate::protocol::ROOM_MAX_PLAYERS {
            errors.push(format!(
                "room.max_players 必须在 1–{}",
                crate::protocol::ROOM_MAX_PLAYERS
            ));
        }
        if self.room.idle_timeout_secs == 0 || self.room.idle_timeout_secs > 3_600 {
            errors.push("room.idle_timeout_secs 必须在 1–3600".to_string());
        }
        if self.room.state_persist {
            errors.push("room.state_persist=true 尚未实现；MVP 只持久化名单/审计".to_string());
        }

        if self.moderation.data_dir.trim().is_empty() {
            errors.push("moderation.data_dir 不能为空".to_string());
        } else if !Path::new(&self.moderation.data_dir).is_absolute() {
            errors.push("moderation.data_dir 必须是绝对路径".to_string());
        }
        if self.moderation.identity == IdentityMode::Signed {
            errors.push(
                "moderation.identity=signed 尚未实现（Phase 1.5）；当前只支持 soft".to_string(),
            );
        }
        if self.moderation.ban_message.chars().count() > 200 {
            errors.push("moderation.ban_message 最多 200 字符".to_string());
        }

        if self.limits.max_connections == 0 {
            errors.push("limits.max_connections 必须大于 0".to_string());
        }
        if self.limits.max_connections_per_ip == 0 {
            errors.push("limits.max_connections_per_ip 必须大于 0".to_string());
        }
        if self.limits.join_per_ip_per_min == 0
            || self.limits.join_global_per_min == 0
            || self.limits.join_failures_before_backoff == 0
            || self.limits.requests_per_second_per_player == 0
            || self.limits.game_per_second_per_player == 0
        {
            errors.push("limits 里的限流值必须大于 0".to_string());
        }

        if self.admin.socket.trim().is_empty() {
            errors.push("admin.socket 不能为空".to_string());
        } else if !Path::new(&self.admin.socket).is_absolute() {
            errors.push("admin.socket 必须是绝对路径".to_string());
        }
        if self.admin.audit_log.trim().is_empty() {
            errors.push("admin.audit_log 不能为空".to_string());
        } else if !Path::new(&self.admin.audit_log).is_absolute() {
            errors.push("admin.audit_log 必须是绝对路径".to_string());
        }
        if self.admin.audit_retention_days == 0 || self.admin.audit_retention_days > 3_650 {
            errors.push("admin.audit_retention_days 必须在 1–3650".to_string());
        }
        if self.admin.audit_max_bytes < 4_096 {
            errors.push("admin.audit_max_bytes 至少 4096".to_string());
        }
        match parse_socket_mode(&self.admin.socket_mode) {
            Ok(0o660) | Ok(0o600) => {}
            Ok(_) => errors.push("admin.socket_mode 只允许 0660 或 0600".to_string()),
            Err(error) => errors.push(format!("admin.socket_mode: {error}")),
        }

        if !self.authority.url.is_empty() {
            match url::Url::parse(&self.authority.url) {
                Ok(parsed) => {
                    if parsed.scheme() != "http" && parsed.scheme() != "https" {
                        errors.push("authority.url 必须是 http 或 https".to_string());
                    }
                    if !matches!(
                        parsed.host_str(),
                        Some("127.0.0.1") | Some("localhost") | Some("::1")
                    ) {
                        errors.push("authority.url 必须指向回环地址".to_string());
                    }
                }
                Err(_) => errors.push("authority.url 不是合法 URL".to_string()),
            }
            if self.authority.secret_file.trim().is_empty() && !has_inline_authority_secret {
                errors.push("authority.url 已配置时 authority.secret_file 不能为空".to_string());
            } else if !self.authority.secret_file.trim().is_empty()
                && !Path::new(&self.authority.secret_file).is_absolute()
            {
                errors.push("authority.secret_file 必须是绝对路径".to_string());
            }
        }
        if self.authority.timeout_secs == 0 || self.authority.timeout_secs > 120 {
            errors.push("authority.timeout_secs 必须在 1–120".to_string());
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }
}

fn apply_cli(config: &mut Config, cli: &CliOverrides) -> Result<(), String> {
    if let Some(value) = &cli.listen {
        config.server.listen = value.clone();
    }
    if let Some(value) = cli.port {
        config.server.port = value;
    }
    if let Some(value) = &cli.public_url {
        config.server.public_url = value.clone();
    }
    if let Some(value) = cli.allow_public {
        config.server.allow_public = value;
    }
    if let Some(value) = cli.insecure_http {
        config.server.insecure_http = value;
    }
    if let Some(value) = &cli.trusted_proxies {
        config.server.trusted_proxies = value.clone();
    }
    if cli.trust_proxy == Some(true) {
        config.server.trusted_proxies = vec!["127.0.0.1/32".to_string()];
    }
    if let Some(value) = cli.persistent {
        config.room.persistent = value;
    }
    if let Some(value) = &cli.code {
        config.room.code = value.clone();
    }
    if let Some(value) = cli.max_players {
        config.room.max_players = value;
    }
    if let Some(value) = cli.idle_timeout_secs {
        config.room.idle_timeout_secs = value;
    }
    if let Some(value) = &cli.tls_cert {
        config.tls.cert = value.clone();
    }
    if let Some(value) = &cli.tls_key {
        config.tls.key = value.clone();
    }
    if let Some(value) = &cli.data_dir {
        config.moderation.data_dir = value.clone();
    }
    if let Some(value) = &cli.whitelist {
        config.moderation.whitelist = value
            .parse()
            .map_err(|error| format!("--whitelist {error}"))?;
    }
    if let Some(value) = &cli.admin_socket {
        config.admin.socket = value.clone();
    }
    if let Some(value) = &cli.log_format {
        config.logging.format = value
            .parse()
            .map_err(|error| format!("--log-format {error}"))?;
    }
    if let Some(value) = &cli.log_level {
        config.logging.level = value
            .parse()
            .map_err(|error| format!("--log-level {error}"))?;
    }
    if let Some(value) = &cli.authority_url {
        config.authority.url = value.clone();
    }
    Ok(())
}

fn apply_env(config: &mut Config, env: &BTreeMap<String, String>) -> Result<(), String> {
    if let Some(value) = env_string(env, "DSH_PIGGY_SERVER_LISTEN") {
        config.server.listen = value;
    }
    if let Some(value) = env_u16(env, "DSH_PIGGY_SERVER_PORT")? {
        config.server.port = value;
    }
    if let Some(value) = env_string(env, "DSH_PIGGY_SERVER_PUBLIC_URL") {
        config.server.public_url = value;
    }
    if let Some(value) = env_bool(env, "DSH_PIGGY_SERVER_ALLOW_PUBLIC")? {
        config.server.allow_public = value;
    }
    if let Some(value) = env_bool(env, "DSH_PIGGY_SERVER_INSECURE_HTTP")? {
        config.server.insecure_http = value;
    }
    if let Some(value) = env_string(env, "DSH_PIGGY_SERVER_TRUSTED_PROXIES") {
        config.server.trusted_proxies = split_list(&value);
    }
    if let Some(value) = env_u64(env, "DSH_PIGGY_SERVER_SHUTDOWN_GRACE_SECS")? {
        config.server.shutdown_grace_secs = value;
    }

    if let Some(value) = env_string(env, "DSH_PIGGY_ROOM_CODE") {
        config.room.code = value;
    }
    if let Some(value) = env_bool(env, "DSH_PIGGY_ROOM_PERSISTENT")? {
        config.room.persistent = value;
    }
    if let Some(value) = env_usize(env, "DSH_PIGGY_ROOM_MAX_PLAYERS")? {
        config.room.max_players = value;
    }
    if let Some(value) = env_u64(env, "DSH_PIGGY_ROOM_IDLE_TIMEOUT_SECS")? {
        config.room.idle_timeout_secs = value;
    }

    if let Some(value) = env_string(env, "DSH_PIGGY_TLS_CERT") {
        config.tls.cert = value;
    }
    if let Some(value) = env_string(env, "DSH_PIGGY_TLS_KEY") {
        config.tls.key = value;
    }

    if let Some(value) = env_string(env, "DSH_PIGGY_MODERATION_DATA_DIR") {
        config.moderation.data_dir = value;
    }
    if let Some(value) = env_string(env, "DSH_PIGGY_MODERATION_WHITELIST") {
        config.moderation.whitelist = value
            .parse()
            .map_err(|error| format!("DSH_PIGGY_MODERATION_WHITELIST {error}"))?;
    }
    if let Some(value) = env_string(env, "DSH_PIGGY_MODERATION_IDENTITY") {
        config.moderation.identity = value
            .parse()
            .map_err(|error| format!("DSH_PIGGY_MODERATION_IDENTITY {error}"))?;
    }
    if let Some(value) = env_string(env, "DSH_PIGGY_MODERATION_WHITELIST_MATCH") {
        config.moderation.whitelist_match = value
            .parse()
            .map_err(|error| format!("DSH_PIGGY_MODERATION_WHITELIST_MATCH {error}"))?;
    }
    if let Some(value) = env_bool(env, "DSH_PIGGY_MODERATION_REVALIDATE_ON_RELOAD")? {
        config.moderation.revalidate_on_reload = value;
    }
    if let Some(value) = env_string(env, "DSH_PIGGY_MODERATION_BAN_MESSAGE") {
        config.moderation.ban_message = value;
    }
    if let Some(value) = env_bool(env, "DSH_PIGGY_MODERATION_EXPOSE_IDENTITY_HINT")? {
        config.moderation.expose_identity_hint = value;
    }
    if let Some(value) = env_bool(env, "DSH_PIGGY_MODERATION_ALLOW_EMPTY_WHITELIST")? {
        config.moderation.allow_empty_whitelist = value;
    }

    if let Some(value) = env_usize(env, "DSH_PIGGY_LIMITS_MAX_CONNECTIONS")? {
        config.limits.max_connections = value;
    }
    if let Some(value) = env_usize(env, "DSH_PIGGY_LIMITS_MAX_CONNECTIONS_PER_IP")? {
        config.limits.max_connections_per_ip = value;
    }
    if let Some(value) = env_u32(env, "DSH_PIGGY_LIMITS_JOIN_PER_IP_PER_MIN")? {
        config.limits.join_per_ip_per_min = value;
    }
    if let Some(value) = env_u32(env, "DSH_PIGGY_LIMITS_JOIN_GLOBAL_PER_MIN")? {
        config.limits.join_global_per_min = value;
    }
    if let Some(value) = env_u32(env, "DSH_PIGGY_LIMITS_JOIN_FAILURES_BEFORE_BACKOFF")? {
        config.limits.join_failures_before_backoff = value;
    }
    if let Some(value) = env_u32(env, "DSH_PIGGY_LIMITS_REQUESTS_PER_SECOND_PER_PLAYER")? {
        config.limits.requests_per_second_per_player = value;
    }
    if let Some(value) = env_u32(env, "DSH_PIGGY_LIMITS_GAME_PER_SECOND_PER_PLAYER")? {
        config.limits.game_per_second_per_player = value;
    }

    if let Some(value) = env_string(env, "DSH_PIGGY_ADMIN_SOCKET") {
        config.admin.socket = value;
    }
    if let Some(value) = env_string(env, "DSH_PIGGY_ADMIN_AUDIT_LOG") {
        config.admin.audit_log = value;
    }
    if let Some(value) = env_u32(env, "DSH_PIGGY_ADMIN_AUDIT_RETENTION_DAYS")? {
        config.admin.audit_retention_days = value;
    }
    if let Some(value) = env_u64(env, "DSH_PIGGY_ADMIN_AUDIT_MAX_BYTES")? {
        config.admin.audit_max_bytes = value;
    }
    if let Some(value) = env_string(env, "DSH_PIGGY_ADMIN_SOCKET_MODE") {
        config.admin.socket_mode = value;
    }
    if let Some(value) = env_string(env, "DSH_PIGGY_ADMIN_SOCKET_GROUP") {
        config.admin.socket_group = value;
    }

    if let Some(value) = env_string(env, "DSH_PIGGY_AUTHORITY_URL") {
        config.authority.url = value;
    }
    if let Some(value) = env_string(env, "DSH_PIGGY_AUTHORITY_SECRET_FILE") {
        config.authority.secret_file = value;
    }
    if let Some(value) = env_u64(env, "DSH_PIGGY_AUTHORITY_TIMEOUT_SECS")? {
        config.authority.timeout_secs = value;
    }

    if let Some(value) = env_string(env, "DSH_PIGGY_LOGGING_FORMAT") {
        config.logging.format = value
            .parse()
            .map_err(|error| format!("DSH_PIGGY_LOGGING_FORMAT {error}"))?;
    }
    if let Some(value) = env_string(env, "DSH_PIGGY_LOGGING_LEVEL") {
        config.logging.level = value
            .parse()
            .map_err(|error| format!("DSH_PIGGY_LOGGING_LEVEL {error}"))?;
    }
    if let Some(value) = env_bool(env, "DSH_PIGGY_LOGGING_LOG_CLIENT_IP")? {
        config.logging.log_client_ip = value;
    }

    Ok(())
}

fn env_string(env: &BTreeMap<String, String>, key: &str) -> Option<String> {
    env.get(key).cloned()
}

fn env_bool(env: &BTreeMap<String, String>, key: &str) -> Result<Option<bool>, String> {
    let Some(raw) = env.get(key) else {
        return Ok(None);
    };
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(Some(true)),
        "0" | "false" | "no" | "off" => Ok(Some(false)),
        _ => Err(format!("环境变量 {key} 必须是 true/false")),
    }
}

fn env_u64(env: &BTreeMap<String, String>, key: &str) -> Result<Option<u64>, String> {
    let Some(raw) = env.get(key) else {
        return Ok(None);
    };
    raw.trim()
        .parse::<u64>()
        .map(Some)
        .map_err(|_| format!("环境变量 {key} 必须是非负整数"))
}

fn env_u32(env: &BTreeMap<String, String>, key: &str) -> Result<Option<u32>, String> {
    let Some(raw) = env.get(key) else {
        return Ok(None);
    };
    raw.trim()
        .parse::<u32>()
        .map(Some)
        .map_err(|_| format!("环境变量 {key} 必须是非负整数（32 位）"))
}

fn env_u16(env: &BTreeMap<String, String>, key: &str) -> Result<Option<u16>, String> {
    let Some(raw) = env.get(key) else {
        return Ok(None);
    };
    raw.trim()
        .parse::<u16>()
        .map(Some)
        .map_err(|_| format!("环境变量 {key} 必须是 0–65535 的整数"))
}

fn env_usize(env: &BTreeMap<String, String>, key: &str) -> Result<Option<usize>, String> {
    let Some(raw) = env.get(key) else {
        return Ok(None);
    };
    raw.trim()
        .parse::<usize>()
        .map(Some)
        .map_err(|_| format!("环境变量 {key} 必须是非负整数"))
}

fn split_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(ToString::to_string)
        .collect()
}

pub fn parse_socket_mode(raw: &str) -> Result<u32, String> {
    let trimmed = raw.trim();
    let digits = trimmed
        .strip_prefix("0o")
        .or_else(|| trimmed.strip_prefix("0O"))
        .unwrap_or(trimmed);
    let value =
        u32::from_str_radix(digits, 8).map_err(|_| format!("不是合法的八进制权限：{raw}"))?;
    match value {
        0o660 | 0o600 => Ok(value),
        _ => Err(format!("只允许 0660 或 0600：{raw}")),
    }
}

/// admin CLI 只需要 socket 路径；不启动完整配置校验（服务可能未运行）。
pub fn peek_admin_socket(
    config_path: Option<&Path>,
    env: &BTreeMap<String, String>,
    cli_socket: Option<&str>,
) -> Result<PathBuf, String> {
    if let Some(value) = cli_socket.filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(value));
    }
    if let Some(value) = env
        .get("DSH_PIGGY_ADMIN_SOCKET")
        .filter(|value| !value.is_empty())
    {
        return Ok(PathBuf::from(value));
    }
    if let Some(path) = config_path {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("读取配置文件 {} 失败：{error}", path.display()))?;
        let value: toml::Value = toml::from_str(&text)
            .map_err(|error| format!("配置文件 {} 解析失败：{error}", path.display()))?;
        if let Some(socket) = value
            .get("admin")
            .and_then(|admin| admin.get("socket"))
            .and_then(toml::Value::as_str)
            .filter(|value| !value.is_empty())
        {
            return Ok(PathBuf::from(socket));
        }
    }
    Ok(PathBuf::from(DEFAULT_ADMIN_SOCKET))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(1);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join("test-tmp")
                .join(format!(
                    "{name}-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::SeqCst)
                ));
            std::fs::create_dir_all(&dir).expect("temp dir");
            Self(dir)
        }

        fn write(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, text).expect("write config");
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    fn load_with(
        config: &str,
        env_pairs: &[(&str, &str)],
        cli: CliOverrides,
    ) -> Result<LoadedConfig, String> {
        let temp = TempDir::new("config");
        let path = temp.write("room.toml", config);
        let mut cli = cli;
        if cli.config.is_none() {
            cli.config = Some(path.display().to_string());
        }
        load(&ConfigSources {
            cli,
            env: env(env_pairs),
        })
    }

    #[test]
    fn defaults_match_design() {
        let config = Config::default();
        assert_eq!(config.server.listen, "127.0.0.1");
        assert_eq!(config.server.port, 47_824);
        assert!(!config.server.allow_public);
        assert!(!config.server.insecure_http);
        assert_eq!(config.room.max_players, 32);
        assert_eq!(config.room.idle_timeout_secs, 45);
        assert_eq!(config.moderation.whitelist, WhitelistMode::Off);
        assert_eq!(config.admin.socket, DEFAULT_ADMIN_SOCKET);
        assert_eq!(config.admin.socket_mode, "0660");
        assert_eq!(config.logging.format, LogFormat::Text);
    }

    #[test]
    fn cli_beats_env_beats_file() {
        let loaded = load_with(
            "[server]\nport = 1000\n[room]\nmax_players = 8\n[admin]\n[moderation]\ndata_dir = \"/tmp/dsh-a\"\n",
            &[
                ("DSH_PIGGY_SERVER_PORT", "2000"),
                ("DSH_PIGGY_ROOM_MAX_PLAYERS", "12"),
            ],
            CliOverrides {
                port: Some(3000),
                ..Default::default()
            },
        )
        .expect("load");
        assert_eq!(loaded.config.server.port, 3000);
        assert_eq!(loaded.config.room.max_players, 12);
        assert_eq!(loaded.config.moderation.data_dir, "/tmp/dsh-a".to_string());
    }

    #[test]
    fn env_overrides_file_and_derives_audit_log() {
        let loaded = load_with(
            "[moderation]\ndata_dir = \"/var/lib/a\"\n",
            &[("DSH_PIGGY_MODERATION_DATA_DIR", "/var/lib/b")],
            CliOverrides::default(),
        )
        .expect("load");
        assert_eq!(loaded.config.moderation.data_dir, "/var/lib/b");
        assert_eq!(loaded.config.admin.audit_log, "/var/lib/b/audit.log");
        assert!(loaded.management_plane);
    }

    #[test]
    fn unknown_toml_field_is_rejected() {
        let error =
            load_with("[server]\nprot = 47824\n", &[], CliOverrides::default()).unwrap_err();
        assert!(error.contains("unknown field"), "{error}");
    }

    #[test]
    fn invalid_env_number_is_rejected() {
        let error = load_with(
            "[moderation]\ndata_dir = \"/var/lib/a\"\n",
            &[("DSH_PIGGY_SERVER_PORT", "abc")],
            CliOverrides::default(),
        )
        .unwrap_err();
        assert!(error.contains("DSH_PIGGY_SERVER_PORT"), "{error}");
    }

    #[test]
    fn public_http_requires_explicit_insecure() {
        let mut config = Config::default();
        config.server.listen = "0.0.0.0".to_string();
        config.server.public_url = "http://203.0.113.8:47824".to_string();
        config.server.allow_public = true;
        config.moderation.data_dir = "/var/lib/dsh".to_string();
        config.normalize();
        let error = config.validate().unwrap_err();
        assert!(error.contains("insecure_http"), "{error}");

        config.server.insecure_http = true;
        assert!(config.validate().is_ok(), "{:?}", config.validate());
    }

    #[test]
    fn https_without_tls_requires_loopback() {
        let mut config = Config::default();
        config.server.listen = "0.0.0.0".to_string();
        config.server.public_url = "https://piggy.example.com".to_string();
        config.server.allow_public = true;
        config.moderation.data_dir = "/var/lib/dsh".to_string();
        config.normalize();
        let error = config.validate().unwrap_err();
        assert!(error.contains("反向代理"), "{error}");

        config.server.listen = "127.0.0.1".to_string();
        assert!(config.validate().is_ok());

        // Docker/Caddy：容器内监听 0.0.0.0，但显式配置了反代网段。
        config.server.listen = "0.0.0.0".to_string();
        config.server.trusted_proxies = vec!["172.28.0.0/24".to_string()];
        assert!(config.validate().is_ok());
    }

    #[test]
    fn trusted_proxies_reject_default_route() {
        let mut config = Config::default();
        config.server.trusted_proxies = vec!["0.0.0.0/0".to_string()];
        config.moderation.data_dir = "/var/lib/dsh".to_string();
        config.normalize();
        let error = config.validate().unwrap_err();
        assert!(error.contains("0.0.0.0/0"), "{error}");
    }

    #[test]
    fn legacy_flags_still_work_without_config() {
        let loaded = load(&ConfigSources {
            cli: CliOverrides {
                listen: Some("0.0.0.0".to_string()),
                public_url: Some("http://203.0.113.8:47824".to_string()),
                allow_public: Some(true),
                insecure_http: Some(true),
                ..Default::default()
            },
            env: BTreeMap::new(),
        })
        .expect("legacy flags");
        assert!(!loaded.management_plane);
        assert!(loaded.config_path.is_none());
    }

    #[test]
    fn signed_identity_is_not_enabled_yet() {
        let error = load_with(
            "[moderation]\ndata_dir = \"/var/lib/a\"\nidentity = \"signed\"\n",
            &[],
            CliOverrides::default(),
        )
        .unwrap_err();
        assert!(error.contains("signed"), "{error}");
    }

    #[test]
    fn legacy_authority_secret_without_file_is_accepted() {
        let loaded = load(&ConfigSources {
            cli: CliOverrides {
                authority_url: Some("http://127.0.0.1:47825/v1/game".to_string()),
                authority_secret: Some("0123456789abcdef".to_string()),
                ..Default::default()
            },
            env: BTreeMap::new(),
        })
        .expect("legacy authority");
        assert_eq!(
            loaded.authority_secret().unwrap().as_deref(),
            Some("0123456789abcdef")
        );
        assert!(!loaded.management_plane);
    }

    #[test]
    fn deploy_example_is_valid() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("deploy")
            .join("room.example.toml");
        let text = std::fs::read_to_string(path).expect("deploy example");
        let mut config: Config = toml::from_str(&text).expect("parse deploy example");
        config.normalize();
        config.validate().expect("deploy example validates");
    }

    #[test]
    fn socket_mode_parsing() {
        assert_eq!(parse_socket_mode("0660").unwrap(), 0o660);
        assert_eq!(parse_socket_mode("660").unwrap(), 0o660);
        assert_eq!(parse_socket_mode("0o600").unwrap(), 0o600);
        assert!(parse_socket_mode("999").is_err());
        assert!(parse_socket_mode("0777").is_err());
    }

    #[test]
    fn peek_admin_socket_prefers_cli_then_env_then_file() {
        let temp = TempDir::new("peek");
        let path = temp.write("room.toml", "[admin]\nsocket = \"/run/file.sock\"\n");
        let env_map = env(&[("DSH_PIGGY_ADMIN_SOCKET", "/run/env.sock")]);
        assert_eq!(
            peek_admin_socket(Some(&path), &env_map, Some("/run/cli.sock")).unwrap(),
            PathBuf::from("/run/cli.sock")
        );
        assert_eq!(
            peek_admin_socket(Some(&path), &env_map, None).unwrap(),
            PathBuf::from("/run/env.sock")
        );
        assert_eq!(
            peek_admin_socket(Some(&path), &BTreeMap::new(), None).unwrap(),
            PathBuf::from("/run/file.sock")
        );
        assert_eq!(
            peek_admin_socket(None, &BTreeMap::new(), None).unwrap(),
            PathBuf::from(DEFAULT_ADMIN_SOCKET)
        );
    }
}
