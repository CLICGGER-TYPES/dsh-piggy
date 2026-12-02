use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use clap::Parser;
use dsh_piggy_room_server::admin::{
    AdminFailure, AdminRoom, AdminServer, AdminServerOptions, AdminService, KickOutcome,
    KickTarget, PlayerRecord, ReloadHandler, RoomStatus,
};
use dsh_piggy_room_server::audit::{events, AuditLog};
use dsh_piggy_room_server::cli::{
    parse_public_url, parse_serve_args, version_text, CliOverrides, PublicUrl, HELP,
};
use dsh_piggy_room_server::config::{self, Config, ConfigSources, LoadedConfig};
use dsh_piggy_room_server::moderation::{self, ModerationPaths, ModerationStore};
use dsh_piggy_room_server::room::Room;
use dsh_piggy_room_server::room_code::{format_room_code, generate_room_code, normalize_room_code};
use dsh_piggy_room_server::server::{start_server, ServerOptions};
use dsh_piggy_room_server::tls::TlsMaterials;
use dsh_piggy_room_server::util::now_ms;
use serde::Serialize;
use serde_json::{json, Value};
use tokio::signal;
use tokio::time::MissedTickBehavior;

#[derive(Serialize)]
struct StartupInfo {
    ok: bool,
    code: String,
    invite: String,
    listen: String,
    #[serde(rename = "publicUrl")]
    public_url: Option<String>,
    protocol: &'static str,
    persistent: bool,
    tls: bool,
    version: String,
    management: bool,
}

#[tokio::main]
async fn main() {
    let code = match run().await {
        Ok(code) => code,
        Err(error) => {
            eprintln!("room-server: {error}");
            1
        }
    };
    std::process::exit(code);
}

async fn run() -> Result<i32, String> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match argv.first().map(String::as_str) {
        Some("admin") => Ok(dsh_piggy_room_server::admin::run_admin_cli(&argv[1..]).await),
        Some("health") => Ok(dsh_piggy_room_server::admin::run_health_cli(&argv[1..]).await),
        Some("check-config") => check_config(&argv[1..]).await,
        Some("serve") => {
            serve(&argv[1..]).await?;
            Ok(0)
        }
        Some("help") => {
            print!("{HELP}");
            Ok(0)
        }
        Some("version") => {
            println!("{}", version_text());
            Ok(0)
        }
        Some(first) if !first.starts_with('-') => Err(format!(
            "未知子命令：{first}（可用 serve/check-config/admin/health）"
        )),
        _ => {
            serve(&argv).await?;
            Ok(0)
        }
    }
}

// ---------------------------------------------------------------------------
// check-config
// ---------------------------------------------------------------------------

#[derive(Debug, Parser)]
#[command(
    name = "dsh-piggy-room-server check-config",
    disable_version_flag = true
)]
struct CheckConfigCli {
    #[arg(long, value_name = "文件")]
    config: Option<String>,
    #[arg(long, help = "输出 JSON")]
    json: bool,
}

async fn check_config(argv: &[String]) -> Result<i32, String> {
    let cli = match CheckConfigCli::try_parse_from(
        std::iter::once("dsh-piggy-room-server check-config".to_string())
            .chain(argv.iter().cloned()),
    ) {
        Ok(cli) => cli,
        Err(error) => match error.kind() {
            clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion => {
                print!("{error}");
                return Ok(0);
            }
            _ => {
                eprint!("{error}");
                return Ok(2);
            }
        },
    };
    let sources = ConfigSources::from_process(CliOverrides {
        config: cli.config,
        ..Default::default()
    });
    match run_check_config(&sources) {
        Ok(output) => {
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&output)
                        .map_err(|error| format!("输出序列化失败：{error}"))?
                );
            } else {
                println!(
                    "配置有效：{}",
                    output["configPath"].as_str().unwrap_or("(无配置文件)")
                );
                if let Some(warnings) = output.get("warnings").and_then(Value::as_array) {
                    for warning in warnings {
                        println!("警告：{}", warning.as_str().unwrap_or(""));
                    }
                }
                if let Some(counts) = output.get("moderation") {
                    println!(
                        "名单：whitelist={} banned-players={} banned-machines={} banned-ips={}",
                        counts["whitelist"],
                        counts["bannedPlayers"],
                        counts["bannedMachines"],
                        counts["bannedIps"]
                    );
                }
            }
            Ok(0)
        }
        Err(error) => {
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({"ok": false, "error": error}))
                        .unwrap_or_else(|_| "{\"ok\":false}".to_string())
                );
            } else {
                eprintln!("配置无效：{error}");
            }
            Ok(1)
        }
    }
}

fn run_check_config(sources: &ConfigSources) -> Result<Value, String> {
    let loaded = config::load(sources)?;
    let mut warnings = Vec::new();
    let mut moderation_counts = Value::Null;

    if loaded.management_plane {
        let data_dir = Path::new(&loaded.config.moderation.data_dir);
        if !data_dir.exists() {
            warnings.push(format!(
                "数据目录 {} 不存在；serve 会创建（0750）",
                data_dir.display()
            ));
        } else {
            if let Ok(metadata) = std::fs::symlink_metadata(data_dir) {
                if metadata.file_type().is_symlink() {
                    return Err(format!("数据目录不能是符号链接：{}", data_dir.display()));
                }
            }
            let store = ModerationStore::load(ModerationPaths::new(data_dir))?;
            let counts = store.counts();
            moderation::check_startup_policy(&loaded.config.moderation, &counts)?;
            moderation_counts = serde_json::to_value(&counts)
                .map_err(|error| format!("名单计数序列化失败：{error}"))?;
        }
        if !loaded.config.authority.url.is_empty() {
            loaded.authority_secret()?;
        }
        let audit_parent = Path::new(&loaded.config.admin.audit_log)
            .parent()
            .map(Path::to_path_buf);
        if let Some(parent) = audit_parent {
            if !parent.exists() {
                warnings.push(format!(
                    "审计目录 {} 不存在；serve 会创建",
                    parent.display()
                ));
            }
        }
        let socket_parent = Path::new(&loaded.config.admin.socket)
            .parent()
            .map(Path::to_path_buf);
        if let Some(parent) = socket_parent {
            if !parent.exists() {
                warnings.push(format!(
                    "admin socket 目录 {} 不存在；serve 会创建（0750）",
                    parent.display()
                ));
            }
        }
    } else {
        warnings.push(
            "没有 --config/DSH_PIGGY_CONFIG/管理面环境变量：按 0.2 旧模式启动，不启用审核/审计/admin"
                .to_string(),
        );
    }

    let mut output = loaded.summary();
    output["warnings"] = json!(warnings);
    output["moderation"] = moderation_counts;
    Ok(output)
}

// ---------------------------------------------------------------------------
// serve
// ---------------------------------------------------------------------------

async fn serve(argv: &[String]) -> Result<(), String> {
    let command = parse_serve_args(argv)?;
    if command.help {
        print!("{HELP}");
        return Ok(());
    }
    if command.version {
        println!("{}", version_text());
        return Ok(());
    }

    let sources = ConfigSources::from_process(command.overrides.clone());
    let loaded = config::load(&sources)?;
    let config = loaded.config.clone();

    if config.server.insecure_http {
        eprintln!(
            "room-server: 警告：启用了 insecure_http，公网明文会暴露房间码和玩家资料；仅建议测试。"
        );
    }

    let management = if loaded.management_plane {
        prepare_management(&loaded)?
    } else {
        None
    };

    let tls = if config.tls.cert.is_empty() {
        None
    } else {
        let cert_pem = std::fs::read(&config.tls.cert)
            .map_err(|error| format!("tls.cert 读取失败：{}: {error}", config.tls.cert))?;
        let key_pem = std::fs::read(&config.tls.key)
            .map_err(|error| format!("tls.key 读取失败：{}: {error}", config.tls.key))?;
        Some(TlsMaterials { cert_pem, key_pem })
    };
    let tls_enabled = tls.is_some();
    let code = if config.room.code.is_empty() {
        generate_room_code()
    } else {
        normalize_room_code(&config.room.code)
            .ok_or_else(|| "room.code 无效，应为 4 位，例如 7K2M".to_string())?
    };
    let public_url = parse_public_url(&config.server.public_url)?;
    let advertised_host = match &public_url {
        Some(url) => url.host.clone(),
        None if config.server.listen == "0.0.0.0" => {
            return Err("需要 server.public_url 或具体的 server.listen 地址".to_string())
        }
        None => config.server.listen.clone(),
    };
    let advertised_port = public_url
        .as_ref()
        .map(|url| url.port)
        .or(if config.server.port == 0 {
            None
        } else {
            Some(config.server.port)
        });
    let proxy_https = public_url
        .as_ref()
        .is_some_and(|url| url.protocol == "https")
        && !tls_enabled;
    let trust_proxy = !config.server.trusted_proxies.is_empty() || proxy_https;

    let authority_secret = loaded.authority_secret()?;
    let authority_enabled = !config.authority.url.is_empty();
    let options = ServerOptions {
        code: code.clone(),
        listen_address: config.server.listen.clone(),
        port: config.server.port,
        advertised_host: advertised_host.clone(),
        advertised_port,
        allow_public: config.server.allow_public,
        trust_proxy,
        persistent: config.room.persistent,
        authority: authority_enabled,
        authority_url: if authority_enabled {
            Some(config.authority.url.clone())
        } else {
            None
        },
        authority_secret,
        tls,
        log: true,
        join_limit: Some(Default::default()),
    };

    let handle = start_server(options).await?;
    let port = handle.port();

    let config_lock = Arc::new(RwLock::new(config.clone()));
    let mut admin_server = None;
    let mut runtime = None;
    if let Some(management) = management {
        let reloader = Arc::new(RuntimeReloader {
            sources: sources.clone(),
            config: config_lock.clone(),
            moderation: management.moderation.clone(),
        });
        let service = Arc::new(AdminService::new(
            config_lock.clone(),
            management.moderation.clone(),
            management.audit.clone(),
            Arc::new(RoomAdmin {
                room: handle.room(),
                config: config_lock.clone(),
            }),
            Some(reloader.clone()),
            PathBuf::from(&config.admin.socket),
        ));
        let socket_mode = config
            .admin
            .socket_mode_bits()
            .map_err(|error| format!("admin.socket_mode: {error}"))?;
        match AdminServer::start(
            service,
            AdminServerOptions {
                socket_path: PathBuf::from(&config.admin.socket),
                socket_mode,
                socket_group: Some(config.admin.socket_group.clone()),
            },
        )
        .await
        {
            Ok(server) => admin_server = Some(server),
            Err(error) => {
                handle.close().await;
                return Err(error);
            }
        }
        let _ = management.audit.write_durable(
            events::SERVER_START,
            "ok",
            json!({
                "version": version_text(),
                "listen": format!("{}:{}", config.server.listen, port),
                "management": true,
                "whitelist": config.moderation.whitelist.to_string(),
            }),
        );
        runtime = Some(Runtime {
            moderation: management.moderation,
            audit: management.audit,
            reloader,
        });
    }

    let protocol = if tls_enabled { "https" } else { "http" };
    let origin = match &public_url {
        Some(url) => url.origin.clone(),
        None => format!("{protocol}://{advertised_host}:{port}"),
    };
    let display_code = format_room_code(&code);
    let info = StartupInfo {
        ok: true,
        code: display_code.clone(),
        invite: format!("{}/#{}", origin.trim_end_matches('/'), display_code),
        listen: format!("{}:{port}", config.server.listen),
        public_url: public_url
            .as_ref()
            .map(|url: &PublicUrl| url.origin.clone()),
        protocol,
        persistent: config.room.persistent,
        tls: tls_enabled,
        version: version_text(),
        management: runtime.is_some(),
    };
    println!(
        "{}",
        serde_json::to_string(&info).map_err(|error| format!("启动信息序列化失败：{error}"))?
    );

    run_until_shutdown(
        handle,
        admin_server.take(),
        runtime,
        config.server.shutdown_grace_secs,
    )
    .await;
    Ok(())
}

struct Management {
    moderation: Arc<ModerationStore>,
    audit: Arc<AuditLog>,
}

struct Runtime {
    moderation: Arc<ModerationStore>,
    audit: Arc<AuditLog>,
    reloader: Arc<RuntimeReloader>,
}

impl Runtime {
    fn reload(&self) -> Result<Vec<String>, String> {
        self.reloader.reload()
    }
}

fn prepare_management(loaded: &LoadedConfig) -> Result<Option<Management>, String> {
    let config = &loaded.config;
    let data_dir = Path::new(&config.moderation.data_dir);
    moderation::ensure_data_dir(data_dir)?;
    let moderation = Arc::new(ModerationStore::load(ModerationPaths::new(data_dir))?);
    let counts = moderation.counts();
    moderation::check_startup_policy(&config.moderation, &counts)?;
    let audit = Arc::new(AuditLog::open(
        &config.admin.audit_log,
        config.admin.audit_max_bytes,
        config.admin.audit_retention_days,
    )?);
    Ok(Some(Management { moderation, audit }))
}

async fn run_until_shutdown(
    handle: dsh_piggy_room_server::ServerHandle,
    mut admin_server: Option<AdminServer>,
    runtime: Option<Runtime>,
    grace_secs: u64,
) {
    let mut stop_rx = handle.subscribe();
    let stop = async move {
        let _ = stop_rx.wait_for(|value| value.is_some()).await;
    };
    tokio::pin!(stop);

    let shutdown = shutdown_signal();
    tokio::pin!(shutdown);

    let mut hangup = hangup_signal_source();
    let mut sweeper = tokio::time::interval(Duration::from_secs(30));
    sweeper.set_missed_tick_behavior(MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            _ = &mut shutdown => break,
            _ = &mut stop => break,
            _ = hangup_signal_wait(&mut hangup) => {
                if let Some(runtime) = &runtime {
                    match runtime.reload() {
                        Ok(changed) => {
                            let _ = runtime.audit.write_durable(
                                events::RELOAD,
                                "ok",
                                json!({"scope": "all", "changed": changed, "trigger": "sighup"}),
                            );
                            eprintln!("room-server: SIGHUP reload 完成：{}", changed.join(","));
                        }
                        Err(error) => {
                            let _ = runtime.audit.write_durable(
                                events::CONFIG_ERROR,
                                "fail",
                                json!({"scope": "all", "error": error, "trigger": "sighup"}),
                            );
                            eprintln!("room-server: SIGHUP reload 失败，保留上一版：{error}");
                        }
                    }
                }
            }
            _ = sweeper.tick() => {
                if let Some(runtime) = &runtime {
                    match runtime.moderation.sweep_expired(now_ms()) {
                        Ok(expired) => {
                            for ban in expired {
                                let _ = runtime.audit.write(
                                    events::BAN_EXPIRED,
                                    "ok",
                                    json!({
                                        "target": {"type": ban.kind, "value": ban.value},
                                        "expiresAt": ban.expires_at,
                                    }),
                                );
                            }
                        }
                        Err(error) => eprintln!("room-server: 清理过期封禁失败：{error}"),
                    }
                    runtime.audit.maybe_cleanup(now_ms());
                }
            }
        }
    }

    if let Some(runtime) = &runtime {
        let _ = runtime.audit.write_durable(
            events::SERVER_STOP,
            "ok",
            json!({"version": version_text()}),
        );
    }
    if let Some(server) = admin_server.take() {
        server.close().await;
    }
    if grace_secs > 0 {
        let _ = tokio::time::timeout(Duration::from_secs(grace_secs), handle.close()).await;
    } else {
        handle.close().await;
    }
}

// ---------------------------------------------------------------------------
// Room admin adapter（kick 留给下一块接线）
// ---------------------------------------------------------------------------

struct RoomAdmin {
    room: Arc<Room>,
    config: Arc<RwLock<Config>>,
}

impl AdminRoom for RoomAdmin {
    fn status(&self) -> RoomStatus {
        let snapshot = self.room.snapshot();
        let max_players = self
            .config
            .read()
            .map(|config| config.room.max_players)
            .unwrap_or_else(|_| dsh_piggy_room_server::protocol::ROOM_MAX_PLAYERS);
        let players = snapshot
            .get("players")
            .and_then(Value::as_array)
            .map(Vec::len)
            .unwrap_or_else(|| self.room.player_count());
        RoomStatus {
            code: Some(format_room_code(self.room.code())),
            persistent: self.room.persistent(),
            players,
            max_players,
            closing: self.room.is_closing(),
        }
    }

    fn players(&self) -> Vec<PlayerRecord> {
        let snapshot = self.room.snapshot();
        snapshot
            .get("players")
            .and_then(Value::as_array)
            .map(|players| {
                players
                    .iter()
                    .map(|player| PlayerRecord {
                        player_id: player.get("id").and_then(Value::as_str).map(str::to_string),
                        name: player
                            .get("name")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        ..Default::default()
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn kick(
        &self,
        _target: &KickTarget,
        _reason: Option<&str>,
    ) -> Result<KickOutcome, AdminFailure> {
        Err(AdminFailure::new(
            "kick-not-wired",
            "Room kick 接口由下一块网络层接线；ban 已落盘，重启/重新 join 时生效",
        ))
    }
}

// ---------------------------------------------------------------------------
// reload
// ---------------------------------------------------------------------------

struct RuntimeReloader {
    sources: ConfigSources,
    config: Arc<RwLock<Config>>,
    moderation: Arc<ModerationStore>,
}

impl ReloadHandler for RuntimeReloader {
    fn reload(&self) -> Result<Vec<String>, String> {
        let loaded = config::load(&self.sources)?;
        let next = loaded.config;
        let mut changed = Vec::new();
        {
            let current = self.config.read().map_err(|_| "配置锁已损坏".to_string())?;
            let immutable: Vec<&'static str> = [
                ("server.listen", current.server.listen != next.server.listen),
                ("server.port", current.server.port != next.server.port),
                (
                    "server.public_url",
                    current.server.public_url != next.server.public_url,
                ),
                (
                    "server.allow_public",
                    current.server.allow_public != next.server.allow_public,
                ),
                (
                    "server.insecure_http",
                    current.server.insecure_http != next.server.insecure_http,
                ),
                ("server.tls.cert", current.tls.cert != next.tls.cert),
                ("server.tls.key", current.tls.key != next.tls.key),
                ("room.code", current.room.code != next.room.code),
                (
                    "moderation.data_dir",
                    current.moderation.data_dir != next.moderation.data_dir,
                ),
                ("admin.socket", current.admin.socket != next.admin.socket),
                (
                    "admin.audit_log",
                    current.admin.audit_log != next.admin.audit_log,
                ),
            ]
            .into_iter()
            .filter_map(|(name, changed)| changed.then_some(name))
            .collect();
            if !immutable.is_empty() {
                return Err(format!(
                    "以下字段需要重启，未 reload：{}",
                    immutable.join(", ")
                ));
            }
        }

        let outcome = self.moderation.reload()?;
        moderation::check_startup_policy(&next.moderation, &outcome.counts)?;
        changed.extend(outcome.changed);
        {
            let mut current = self
                .config
                .write()
                .map_err(|_| "配置锁已损坏".to_string())?;
            if *current != next {
                *current = next;
                changed.push("config".to_string());
            }
        }
        changed.sort();
        changed.dedup();
        Ok(changed)
    }
}

// ---------------------------------------------------------------------------
// signals
// ---------------------------------------------------------------------------

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        let mut terminate = match signal::unix::signal(signal::unix::SignalKind::terminate()) {
            Ok(signal) => signal,
            Err(_) => {
                let _ = signal::ctrl_c().await;
                return;
            }
        };
        tokio::select! {
            _ = signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = signal::ctrl_c().await;
    }
}

#[cfg(unix)]
fn hangup_signal_source() -> Option<signal::unix::Signal> {
    signal::unix::signal(signal::unix::SignalKind::hangup()).ok()
}

#[cfg(not(unix))]
fn hangup_signal_source() -> Option<()> {
    None
}

#[cfg(unix)]
async fn hangup_signal_wait(source: &mut Option<signal::unix::Signal>) {
    match source {
        Some(source) => {
            let _ = source.recv().await;
        }
        None => std::future::pending().await,
    }
}

#[cfg(not(unix))]
async fn hangup_signal_wait(_source: &mut Option<()>) {
    std::future::pending().await;
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_admin_reports_snapshot_players() {
        let (shutdown_tx, _) = tokio::sync::watch::channel(None);
        let room = Room::new(
            dsh_piggy_room_server::room::RoomOptions {
                code: "7K2M".to_string(),
                advertised_host: "127.0.0.1".to_string(),
                advertised_port: None,
                actual_port: 47_824,
                persistent: true,
                trust_proxy: false,
                authority: false,
                join_limit: None,
                log: false,
            },
            shutdown_tx,
        )
        .expect("room");
        let admin = RoomAdmin {
            room,
            config: Arc::new(RwLock::new(Config::default())),
        };
        let status = admin.status();
        assert_eq!(status.code.as_deref(), Some("PIG-7K2M"));
        assert_eq!(status.players, 0);
        assert!(admin.kick(&KickTarget::default(), None).is_err());
    }
}
