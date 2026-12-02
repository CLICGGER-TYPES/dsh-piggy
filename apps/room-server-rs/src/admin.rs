//! 本地管理面：Unix socket JSONL 协议 + `admin` CLI。
//!
//! 默认只做 Unix socket；不开放 TCP admin、不做 Web/RCON。
//! 与房间的 kick 对接通过 `AdminRoom` trait；网络层后续实现并注入。
//! 名单类操作（ban/unban/banlist/whitelist）在本模块直接落盘并审计。

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use clap::{Parser, Subcommand};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::audit::{self, events, AuditLog};
use crate::cli::{build_info, version_text};
use crate::config::{self, Config};
use crate::moderation::{BanKind, ModerationStore, NewBan, NewWhitelistEntry, WhitelistQuery};

pub const MAX_ADMIN_LINE: usize = 64 * 1024;
pub const MAX_ADMIN_COMMANDS_PER_CONNECTION: usize = 100;
pub const ADMIN_CONNECTION_TIMEOUT: Duration = Duration::from_secs(5);

static PROBE_COUNTER: AtomicU64 = AtomicU64::new(1);

// ---------------------------------------------------------------------------
// Room 接口（留给网络层接线）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RoomStatus {
    pub code: Option<String>,
    pub persistent: bool,
    pub players: usize,
    pub max_players: usize,
    pub closing: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlayerRecord {
    pub player_id: Option<String>,
    pub name: Option<String>,
    pub player_key: Option<String>,
    pub machine_code: Option<String>,
    pub pig_id: Option<String>,
    pub install_id: Option<String>,
    pub client_ip: Option<String>,
    pub joined_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct KickTarget {
    pub player_id: Option<String>,
    pub player_key: Option<String>,
    pub machine_code: Option<String>,
    pub pig_id: Option<String>,
    pub install_id: Option<String>,
    pub client_ip: Option<String>,
}

impl KickTarget {
    pub fn count(&self) -> usize {
        [
            &self.player_id,
            &self.player_key,
            &self.machine_code,
            &self.pig_id,
            &self.install_id,
            &self.client_ip,
        ]
        .iter()
        .filter(|value| value.is_some())
        .count()
    }
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct KickOutcome {
    pub matched: usize,
    pub already_left: bool,
}

#[derive(Debug, Clone)]
pub struct AdminFailure {
    pub reason: String,
    pub message: String,
}

impl AdminFailure {
    pub fn new(reason: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            message: message.into(),
        }
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new("bad-request", message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new("internal", message)
    }
}

/// 房间控制接口。`kick` 由网络层实现；本块只定义契约。
pub trait AdminRoom: Send + Sync {
    fn status(&self) -> RoomStatus;
    fn players(&self) -> Vec<PlayerRecord>;
    fn kick(&self, target: &KickTarget, reason: Option<&str>) -> Result<KickOutcome, AdminFailure>;
}

/// reload 回调：main 负责重新读配置并检查不可热更新字段。
pub trait ReloadHandler: Send + Sync {
    fn reload(&self) -> Result<Vec<String>, String>;
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct AdminActor {
    pub uid: u32,
    pub gid: u32,
    pub pid: Option<u32>,
}

impl AdminActor {
    fn created_by(&self) -> String {
        format!("uid:{}", self.uid)
    }

    fn json(&self) -> Value {
        audit::actor(self.uid, self.gid, self.pid)
    }
}

// ---------------------------------------------------------------------------
// 协议
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct AdminRequest {
    #[serde(default)]
    id: Value,
    cmd: String,
    #[serde(flatten)]
    args: Map<String, Value>,
}

#[derive(Debug, Serialize)]
struct AdminResponse {
    id: Value,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

impl AdminResponse {
    fn ok(id: Value, data: Value) -> Self {
        Self {
            id,
            ok: true,
            data: Some(data),
            reason: None,
            message: None,
        }
    }

    fn fail(id: Value, failure: AdminFailure) -> Self {
        Self {
            id,
            ok: false,
            data: None,
            reason: Some(failure.reason),
            message: Some(failure.message),
        }
    }
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PlayersArgs {
    #[serde(default)]
    verbose: bool,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct KickArgs {
    player_id: Option<String>,
    player_key: Option<String>,
    machine_code: Option<String>,
    pig_id: Option<String>,
    install_id: Option<String>,
    ip: Option<String>,
    reason: Option<String>,
    #[serde(default)]
    ban: bool,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BanArgs {
    #[serde(rename = "type")]
    kind: String,
    value: String,
    reason: Option<String>,
    expires_at: Option<String>,
    note: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UnbanArgs {
    #[serde(rename = "type")]
    kind: String,
    value: String,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BanlistArgs {
    #[serde(rename = "type")]
    kind: Option<String>,
    page: Option<u32>,
    limit: Option<u32>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WhitelistArgs {
    action: String,
    entry: Option<WhitelistEntryInput>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WhitelistEntryInput {
    player_key: Option<String>,
    machine_code: Option<String>,
    pig_id: Option<String>,
    name: Option<String>,
    note: Option<String>,
    enabled: Option<bool>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReloadArgs {
    scope: Option<String>,
}

// ---------------------------------------------------------------------------
// 服务
// ---------------------------------------------------------------------------

pub struct AdminService {
    config: Arc<RwLock<Config>>,
    moderation: Arc<ModerationStore>,
    audit: Arc<AuditLog>,
    room: Arc<dyn AdminRoom>,
    reloader: Option<Arc<dyn ReloadHandler>>,
    started_at: Instant,
    socket_path: PathBuf,
}

impl AdminService {
    pub fn new(
        config: Arc<RwLock<Config>>,
        moderation: Arc<ModerationStore>,
        audit: Arc<AuditLog>,
        room: Arc<dyn AdminRoom>,
        reloader: Option<Arc<dyn ReloadHandler>>,
        socket_path: PathBuf,
    ) -> Self {
        Self {
            config,
            moderation,
            audit,
            room,
            reloader,
            started_at: Instant::now(),
            socket_path,
        }
    }

    /// 处理一条 JSON 请求，返回 JSON 响应。不 panic，错误都变成 `ok:false`。
    pub fn handle_value(&self, raw: Value, actor: Option<AdminActor>) -> Value {
        let id = raw.get("id").cloned().unwrap_or(Value::Null);
        let request: AdminRequest = match serde_json::from_value(raw) {
            Ok(request) => request,
            Err(error) => {
                return to_value(AdminResponse::fail(
                    id,
                    AdminFailure::bad_request(format!("请求不是合法 JSON 对象：{error}")),
                ))
            }
        };
        let response = match self.dispatch(&request.cmd, request.args, actor) {
            Ok(data) => AdminResponse::ok(request.id, data),
            Err(failure) => AdminResponse::fail(request.id, failure),
        };
        to_value(response)
    }

    fn dispatch(
        &self,
        cmd: &str,
        args: Map<String, Value>,
        actor: Option<AdminActor>,
    ) -> Result<Value, AdminFailure> {
        match cmd {
            "status" => self.status(args),
            "players" => self.players(args),
            "kick" => self.kick(args, actor),
            "ban" => self.ban(args, actor),
            "unban" => self.unban(args, actor),
            "banlist" => self.banlist(args),
            "whitelist" => self.whitelist(args, actor),
            "reload" => self.reload(args, actor),
            "health" => self.health(args),
            "version" => self.version(args),
            _ => Err(AdminFailure::new(
                "unknown-command",
                format!("未知命令：{cmd}"),
            )),
        }
    }

    fn status(&self, args: Map<String, Value>) -> Result<Value, AdminFailure> {
        parse_empty(args)?;
        let config = self
            .config
            .read()
            .map_err(|_| AdminFailure::internal("配置锁已损坏"))?;
        let room = self.room.status();
        let counts = self.moderation.counts();
        Ok(json!({
            "version": version_text(),
            "build": build_info(),
            "uptimeSec": self.started_at.elapsed().as_secs(),
            "room": room.code,
            "players": room.players,
            "maxPlayers": room.max_players,
            "persistent": room.persistent,
            "closing": room.closing,
            "whitelist": config.moderation.whitelist.to_string(),
            "bans": counts,
            "authority": if config.authority.url.is_empty() { "host" } else { "server" },
            "socket": self.socket_path.display().to_string(),
        }))
    }

    fn players(&self, args: Map<String, Value>) -> Result<Value, AdminFailure> {
        let args: PlayersArgs = parse_args(args)?;
        let players = self.room.players();
        if args.verbose {
            Ok(json!({ "players": players }))
        } else {
            let compact: Vec<Value> = players
                .iter()
                .map(|player| {
                    json!({
                        "playerId": player.player_id,
                        "name": player.name,
                        "joinedAt": player.joined_at,
                    })
                })
                .collect();
            Ok(json!({ "players": compact }))
        }
    }

    fn kick(
        &self,
        args: Map<String, Value>,
        actor: Option<AdminActor>,
    ) -> Result<Value, AdminFailure> {
        let args: KickArgs = parse_args(args)?;
        let target = KickTarget {
            player_id: args.player_id.clone(),
            player_key: args.player_key.clone(),
            machine_code: args.machine_code.clone(),
            pig_id: args.pig_id.clone(),
            install_id: args.install_id.clone(),
            client_ip: args.ip.clone(),
        };
        if target.count() != 1 {
            return Err(AdminFailure::bad_request(
                "kick 需要且只允许一个目标：playerId/playerKey/machineCode/pigId/installId/ip",
            ));
        }
        self.ensure_audit_ready()?;
        if args.ban && args.reason.as_deref().unwrap_or("").trim().is_empty() {
            return Err(AdminFailure::new(
                "reason-required",
                "kick --ban 需要 --reason",
            ));
        }
        // 先校验 ban 目标，避免“人已踢掉、封禁却写失败”的半成功状态。
        let ban_target = if args.ban {
            Some(ban_target_from_kick(&args)?)
        } else {
            None
        };
        let outcome = match self.room.kick(&target, args.reason.as_deref()) {
            Ok(outcome) => outcome,
            Err(failure) => {
                let _ = self.audit.write_durable(
                    events::KICK,
                    "fail",
                    audit_fields(
                        actor,
                        json!({"target": target, "reason": args.reason, "error": failure.reason}),
                    ),
                );
                return Err(failure);
            }
        };
        self.audit
            .write_durable(
                events::KICK,
                "ok",
                audit_fields(
                    actor,
                    json!({
                        "target": target,
                        "reason": args.reason,
                        "matched": outcome.matched,
                        "alreadyLeft": outcome.already_left,
                    }),
                ),
            )
            .map_err(|error| AdminFailure::new("audit-failed", error))?;

        let mut banned = Value::Null;
        if let Some((kind, value)) = ban_target {
            let reason = args.reason.clone().unwrap_or_default();
            let view = self
                .moderation
                .add_ban(NewBan {
                    kind,
                    value,
                    reason,
                    expires_at: None,
                    created_by: actor.map(|actor| actor.created_by()),
                    note: None,
                })
                .map_err(|error| AdminFailure::new("moderation-failed", error))?;
            self.audit
                .write_durable(
                    events::BAN,
                    "ok",
                    audit_fields(
                        actor,
                        json!({
                            "target": {"type": view.kind, "value": view.value},
                            "expiresAt": view.expires_at,
                            "via": "kick",
                        }),
                    ),
                )
                .map_err(|error| AdminFailure::new("audit-failed", error))?;
            banned = serde_json::to_value(view)
                .map_err(|error| AdminFailure::internal(error.to_string()))?;
        }
        Ok(json!({
            "matched": outcome.matched,
            "alreadyLeft": outcome.already_left,
            "banned": banned,
        }))
    }

    fn ban(
        &self,
        args: Map<String, Value>,
        actor: Option<AdminActor>,
    ) -> Result<Value, AdminFailure> {
        let args: BanArgs = parse_args(args)?;
        let reason = args.reason.unwrap_or_default();
        if reason.trim().is_empty() {
            return Err(AdminFailure::new("reason-required", "ban 需要 --reason"));
        }
        let kind =
            BanKind::from_str(&args.kind).map_err(|error| AdminFailure::bad_request(error))?;
        self.ensure_audit_ready()?;
        let view = self
            .moderation
            .add_ban(NewBan {
                kind,
                value: args.value,
                reason,
                expires_at: args.expires_at,
                created_by: actor.map(|actor| actor.created_by()),
                note: args.note,
            })
            .map_err(|error| AdminFailure::new("moderation-failed", error))?;
        let kicked = self.kick_for_ban(view.kind, &view.value);
        self.audit
            .write_durable(
                events::BAN,
                "ok",
                audit_fields(
                    actor,
                    json!({
                        "target": {"type": view.kind, "value": view.value},
                        "reason": view.reason,
                        "expiresAt": view.expires_at,
                        "kicked": kicked,
                    }),
                ),
            )
            .map_err(|error| AdminFailure::new("audit-failed", error))?;
        Ok(json!({ "ban": view, "kicked": kicked }))
    }

    fn unban(
        &self,
        args: Map<String, Value>,
        actor: Option<AdminActor>,
    ) -> Result<Value, AdminFailure> {
        let args: UnbanArgs = parse_args(args)?;
        let kind =
            BanKind::from_str(&args.kind).map_err(|error| AdminFailure::bad_request(error))?;
        self.ensure_audit_ready()?;
        let removed = self
            .moderation
            .remove_ban(kind, &args.value)
            .map_err(|error| AdminFailure::new("moderation-failed", error))?;
        self.audit
            .write_durable(
                events::UNBAN,
                if removed { "ok" } else { "not-found" },
                audit_fields(
                    actor,
                    json!({"target": {"type": kind, "value": args.value}}),
                ),
            )
            .map_err(|error| AdminFailure::new("audit-failed", error))?;
        Ok(json!({ "removed": removed }))
    }

    fn banlist(&self, args: Map<String, Value>) -> Result<Value, AdminFailure> {
        let args: BanlistArgs = parse_args(args)?;
        let filter = args
            .kind
            .as_deref()
            .map(BanKind::from_str)
            .transpose()
            .map_err(|error| AdminFailure::bad_request(error))?;
        let page = args.page.unwrap_or(1).max(1);
        let limit = args.limit.unwrap_or(100).clamp(1, 500) as usize;
        let mut entries = self.moderation.list_bans(filter);
        let total = entries.len();
        let start = ((page - 1) as usize).saturating_mul(limit);
        entries = entries.into_iter().skip(start).take(limit).collect();
        Ok(json!({
            "entries": entries,
            "total": total,
            "page": page,
            "limit": limit,
        }))
    }

    fn whitelist(
        &self,
        args: Map<String, Value>,
        actor: Option<AdminActor>,
    ) -> Result<Value, AdminFailure> {
        let args: WhitelistArgs = parse_args(args)?;
        match args.action.as_str() {
            "list" => {
                if args.entry.is_some() {
                    return Err(AdminFailure::bad_request("whitelist list 不接受 entry"));
                }
                Ok(json!({ "entries": self.moderation.whitelist_list() }))
            }
            "add" => {
                let input = args
                    .entry
                    .ok_or_else(|| AdminFailure::bad_request("whitelist add 需要 entry"))?;
                self.ensure_audit_ready()?;
                let change = self
                    .moderation
                    .whitelist_add(NewWhitelistEntry {
                        player_key: input.player_key,
                        machine_code: input.machine_code,
                        pig_id: input.pig_id,
                        name: input.name,
                        note: input.note,
                        enabled: input.enabled,
                        added_by: actor.map(|actor| actor.created_by()),
                    })
                    .map_err(|error| AdminFailure::new("moderation-failed", error))?;
                self.audit
                    .write_durable(
                        events::WHITELIST,
                        "ok",
                        audit_fields(
                            actor,
                            json!({
                                "action": "add",
                                "created": change.created,
                                "entry": change.entry,
                            }),
                        ),
                    )
                    .map_err(|error| AdminFailure::new("audit-failed", error))?;
                Ok(json!({ "created": change.created, "entry": change.entry }))
            }
            "remove" => {
                let input = args
                    .entry
                    .ok_or_else(|| AdminFailure::bad_request("whitelist remove 需要 entry"))?;
                self.ensure_audit_ready()?;
                let removed = self
                    .moderation
                    .whitelist_remove(WhitelistQuery {
                        player_key: input.player_key,
                        machine_code: input.machine_code,
                        pig_id: input.pig_id,
                    })
                    .map_err(|error| AdminFailure::new("moderation-failed", error))?;
                self.audit
                    .write_durable(
                        events::WHITELIST,
                        "ok",
                        audit_fields(actor, json!({"action": "remove", "removed": removed})),
                    )
                    .map_err(|error| AdminFailure::new("audit-failed", error))?;
                Ok(json!({ "removed": removed }))
            }
            other => Err(AdminFailure::bad_request(format!(
                "whitelist action 必须是 add/remove/list，收到 {other}"
            ))),
        }
    }

    fn reload(
        &self,
        args: Map<String, Value>,
        actor: Option<AdminActor>,
    ) -> Result<Value, AdminFailure> {
        let args: ReloadArgs = parse_args(args)?;
        let scope = args.scope.as_deref().unwrap_or("all");
        if !matches!(scope, "all" | "lists" | "config") {
            return Err(AdminFailure::bad_request(
                "reload scope 必须是 all/lists/config",
            ));
        }
        self.ensure_audit_ready()?;
        let mut changed = BTreeSet::new();
        let mut counts = None;
        if scope != "config" {
            match self.moderation.reload() {
                Ok(outcome) => {
                    changed.extend(outcome.changed);
                    counts = Some(outcome.counts);
                }
                Err(error) => {
                    let _ = self.audit.write_durable(
                        events::CONFIG_ERROR,
                        "fail",
                        audit_fields(actor, json!({"scope": "lists", "error": error})),
                    );
                    return Err(AdminFailure::new("reload-failed", error));
                }
            }
        }
        if scope != "lists" {
            if let Some(reloader) = &self.reloader {
                match reloader.reload() {
                    Ok(items) => changed.extend(items),
                    Err(error) => {
                        let _ = self.audit.write_durable(
                            events::CONFIG_ERROR,
                            "fail",
                            audit_fields(actor, json!({"scope": "config", "error": error})),
                        );
                        return Err(AdminFailure::new("reload-failed", error));
                    }
                }
            }
        }
        let changed: Vec<String> = changed.into_iter().collect();
        self.audit
            .write_durable(
                events::RELOAD,
                "ok",
                audit_fields(
                    actor,
                    json!({"scope": scope, "changed": changed, "counts": counts}),
                ),
            )
            .map_err(|error| AdminFailure::new("audit-failed", error))?;
        Ok(json!({ "changed": changed, "counts": counts }))
    }

    fn health(&self, args: Map<String, Value>) -> Result<Value, AdminFailure> {
        parse_empty(args)?;
        let config = self
            .config
            .read()
            .map_err(|_| AdminFailure::internal("配置锁已损坏"))?;
        let data_dir = self.moderation.paths().data_dir.clone();
        let data_writable = probe_writable(&data_dir);
        let audit_writable = self.audit.check_writable();
        let socket_ok = self.socket_path.exists();
        let room = self.room.status();
        let authority_configured = !config.authority.url.is_empty();
        let checks = json!({
            "room": {"ok": true, "players": room.players},
            "dataDir": {
                "ok": data_writable.is_ok(),
                "path": data_dir.display().to_string(),
                "error": data_writable.err(),
            },
            "audit": {
                "ok": audit_writable.is_ok(),
                "path": self.audit.path().display().to_string(),
                "error": audit_writable.err(),
            },
            "adminSocket": {
                "ok": socket_ok,
                "path": self.socket_path.display().to_string(),
            },
            "authority": {
                "ok": true,
                "configured": authority_configured,
                "note": if authority_configured { "配置存在；连通性由下一块网络层检查" } else { "未启用" },
            },
        });
        let ok = checks
            .as_object()
            .map(|object| {
                object
                    .values()
                    .all(|check| check.get("ok").and_then(Value::as_bool).unwrap_or(false))
            })
            .unwrap_or(false);
        Ok(json!({ "ok": ok, "checks": checks }))
    }

    fn version(&self, args: Map<String, Value>) -> Result<Value, AdminFailure> {
        parse_empty(args)?;
        Ok(json!({
            "version": version_text(),
            "build": build_info(),
            "target": format!("{}/{}", std::env::consts::OS, std::env::consts::ARCH),
            "protocol": 2,
        }))
    }

    fn ensure_audit_ready(&self) -> Result<(), AdminFailure> {
        self.audit
            .check_writable()
            .map_err(|error| AdminFailure::new("audit-failed", error))
    }

    fn kick_for_ban(&self, kind: BanKind, value: &str) -> usize {
        let target = match kind {
            BanKind::Ip => KickTarget {
                client_ip: Some(value.to_string()),
                ..Default::default()
            },
            BanKind::Player => KickTarget {
                player_key: Some(value.to_string()),
                ..Default::default()
            },
            BanKind::Machine => KickTarget {
                machine_code: Some(value.to_string()),
                ..Default::default()
            },
            BanKind::Pig => KickTarget {
                pig_id: Some(value.to_string()),
                ..Default::default()
            },
            BanKind::Install => KickTarget {
                install_id: Some(value.to_string()),
                ..Default::default()
            },
        };
        self.room
            .kick(&target, Some("banned"))
            .map(|outcome| outcome.matched)
            .unwrap_or(0)
    }
}

fn parse_args<T>(args: Map<String, Value>) -> Result<T, AdminFailure>
where
    T: for<'de> Deserialize<'de> + Default,
{
    serde_json::from_value(Value::Object(args))
        .map_err(|error| AdminFailure::bad_request(format!("参数错误：{error}")))
}

fn parse_empty(args: Map<String, Value>) -> Result<(), AdminFailure> {
    if args.is_empty() {
        Ok(())
    } else {
        Err(AdminFailure::bad_request(format!(
            "该命令不接受参数：{}",
            args.keys().cloned().collect::<Vec<_>>().join(",")
        )))
    }
}

fn audit_fields(actor: Option<AdminActor>, fields: Value) -> Value {
    let mut object = match fields {
        Value::Object(object) => object,
        _ => Map::new(),
    };
    if let Some(actor) = actor {
        object.insert("actor".to_string(), actor.json());
    }
    Value::Object(object)
}

fn ban_target_from_kick(args: &KickArgs) -> Result<(BanKind, String), AdminFailure> {
    if let Some(value) = &args.player_key {
        return Ok((BanKind::Player, value.clone()));
    }
    if let Some(value) = &args.machine_code {
        return Ok((BanKind::Machine, value.clone()));
    }
    if let Some(value) = &args.pig_id {
        return Ok((BanKind::Pig, value.clone()));
    }
    if let Some(value) = &args.install_id {
        return Ok((BanKind::Install, value.clone()));
    }
    if let Some(value) = &args.ip {
        return Ok((BanKind::Ip, value.clone()));
    }
    Err(AdminFailure::bad_request(
        "kick --ban 不能按 playerId 永久封禁；请用 playerKey/machineCode/pigId/installId/ip",
    ))
}

fn to_value(response: AdminResponse) -> Value {
    serde_json::to_value(response).unwrap_or_else(|error| {
        json!({
            "id": null,
            "ok": false,
            "reason": "internal",
            "message": format!("响应序列化失败：{error}"),
        })
    })
}

fn probe_writable(dir: &Path) -> Result<(), String> {
    let name = format!(
        ".health-{}-{}",
        std::process::id(),
        PROBE_COUNTER.fetch_add(1, Ordering::SeqCst)
    );
    let path = dir.join(name);
    let result = (|| -> Result<(), String> {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|error| format!("数据目录不可写：{error}"))?;
        drop(file);
        std::fs::remove_file(&path).map_err(|error| format!("清理探测文件失败：{error}"))?;
        Ok(())
    })();
    let _ = std::fs::remove_file(&path);
    result
}

// ---------------------------------------------------------------------------
// Unix socket server
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct AdminServerOptions {
    pub socket_path: PathBuf,
    pub socket_mode: u32,
    pub socket_group: Option<String>,
}

pub struct AdminServer {
    socket_path: PathBuf,
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl AdminServer {
    pub async fn start(
        service: Arc<AdminService>,
        options: AdminServerOptions,
    ) -> Result<Self, String> {
        let socket_path = options.socket_path;
        if socket_path.as_os_str().is_empty() {
            return Err("admin socket 路径不能为空".to_string());
        }
        if socket_path.as_os_str().len() >= 108 {
            return Err("admin socket 路径过长（Unix socket 上限 108 字节）".to_string());
        }
        if let Some(parent) = socket_path.parent() {
            let existed = parent.exists();
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("创建 socket 目录 {} 失败：{error}", parent.display()))?;
            if !existed {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ =
                        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o750));
                }
            }
        }
        match std::fs::symlink_metadata(&socket_path) {
            Ok(metadata) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::FileTypeExt;
                    if metadata.file_type().is_socket() {
                        std::fs::remove_file(&socket_path).map_err(|error| {
                            format!(
                                "清理旧 admin socket {} 失败：{error}",
                                socket_path.display()
                            )
                        })?;
                    } else {
                        return Err(format!(
                            "admin socket 路径已存在且不是 socket：{}",
                            socket_path.display()
                        ));
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("检查 admin socket 失败：{error}")),
        }

        let listener = UnixListener::bind(&socket_path).map_err(|error| {
            format!("绑定 admin socket {} 失败：{error}", socket_path.display())
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                &socket_path,
                std::fs::Permissions::from_mode(options.socket_mode),
            )
            .map_err(|error| format!("设置 admin socket 权限失败：{error}"))?;
        }
        if let Some(group) = &options.socket_group {
            if let Err(error) = chown_group(&socket_path, group) {
                eprintln!(
                    "room-server: 警告：无法把 admin socket 组设置为 {group}：{error}；请用部署脚本/systemd 设置"
                );
            }
        }

        let (stop, mut stop_rx) = watch::channel(false);
        let path = socket_path.clone();
        let task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = stop_rx.changed() => break,
                    accepted = listener.accept() => {
                        match accepted {
                            Ok((stream, _)) => {
                                let service = service.clone();
                                tokio::spawn(async move {
                                    handle_connection(service, stream).await;
                                });
                            }
                            Err(error) => {
                                eprintln!("room-server: admin accept 失败：{error}");
                                tokio::time::sleep(Duration::from_millis(100)).await;
                            }
                        }
                    }
                }
            }
            let _ = std::fs::remove_file(path);
        });
        Ok(Self {
            socket_path,
            stop,
            task,
        })
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    pub async fn close(self) {
        let _ = self.stop.send_replace(true);
        let _ = tokio::time::timeout(Duration::from_secs(2), self.task).await;
        let _ = std::fs::remove_file(&self.socket_path);
    }
}

async fn handle_connection(service: Arc<AdminService>, stream: UnixStream) {
    let actor = stream.peer_cred().ok().map(|cred| AdminActor {
        uid: cred.uid(),
        gid: cred.gid(),
        pid: cred.pid().and_then(|pid| u32::try_from(pid).ok()),
    });
    let (mut reader, mut writer) = stream.into_split();
    for _ in 0..MAX_ADMIN_COMMANDS_PER_CONNECTION {
        let line = match tokio::time::timeout(
            ADMIN_CONNECTION_TIMEOUT,
            read_line_limited(&mut reader, MAX_ADMIN_LINE),
        )
        .await
        {
            Err(_) => break,
            Ok(Err(error)) if error.kind() == io::ErrorKind::InvalidData => {
                let _ = write_response(
                    &mut writer,
                    &json!({
                        "id": null,
                        "ok": false,
                        "reason": "bad-request",
                        "message": format!("单行超过 {MAX_ADMIN_LINE} 字节"),
                    }),
                )
                .await;
                break;
            }
            Ok(Err(_)) => break,
            Ok(Ok(None)) => break,
            Ok(Ok(Some(line))) => line,
        };
        if line.iter().all(|byte| byte.is_ascii_whitespace()) {
            continue;
        }
        let raw: Value = match serde_json::from_slice(&line) {
            Ok(value) => value,
            Err(error) => {
                let _ = write_response(
                    &mut writer,
                    &json!({
                        "id": null,
                        "ok": false,
                        "reason": "bad-request",
                        "message": format!("JSON 解析失败：{error}"),
                    }),
                )
                .await;
                continue;
            }
        };
        let response = service.handle_value(raw, actor);
        if write_response(&mut writer, &response).await.is_err() {
            break;
        }
    }
}

async fn write_response<W: AsyncWrite + Unpin>(writer: &mut W, response: &Value) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(response)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    bytes.push(b'\n');
    writer.write_all(&bytes).await?;
    writer.flush().await
}

/// 读取一行（含 `\n`），超过 `max` 返回 InvalidData。返回 None 表示 EOF。
async fn read_line_limited<R>(reader: &mut R, max: usize) -> io::Result<Option<Vec<u8>>>
where
    R: AsyncRead + Unpin,
{
    let mut buffer = Vec::new();
    loop {
        let byte = reader.read_u8().await;
        match byte {
            Ok(0) => {
                if buffer.is_empty() {
                    return Ok(None);
                }
                return Ok(Some(buffer));
            }
            Ok(b'\n') => return Ok(Some(buffer)),
            Ok(byte) => {
                buffer.push(byte);
                if buffer.len() > max {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "admin line too long",
                    ));
                }
            }
            Err(error) => return Err(error),
        }
    }
}

fn chown_group(path: &Path, group: &str) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let path = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| "socket 路径包含 NUL".to_string())?;
        let group = CString::new(group).map_err(|_| "组名包含 NUL".to_string())?;
        unsafe {
            let entry = libc::getgrnam(group.as_ptr());
            if entry.is_null() {
                return Err("组不存在".to_string());
            }
            let gid = (*entry).gr_gid;
            if libc::chown(path.as_ptr(), !0 as libc::uid_t, gid) != 0 {
                return Err(io::Error::last_os_error().to_string());
            }
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = (path, group);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// admin CLI
// ---------------------------------------------------------------------------

#[derive(Debug, Parser)]
#[command(name = "dsh-piggy-room-server admin", disable_version_flag = true)]
struct AdminCli {
    #[arg(long, value_name = "路径")]
    socket: Option<String>,
    #[arg(long, value_name = "文件")]
    config: Option<String>,
    #[arg(long, help = "输出原始 JSON")]
    json: bool,
    #[command(subcommand)]
    command: AdminCommand,
}

#[derive(Debug, Subcommand)]
enum AdminCommand {
    /// 版本/uptime/房间/玩家数/封禁计数
    Status,
    /// 当前玩家
    Players {
        #[arg(long)]
        verbose: bool,
    },
    /// 踢人（默认不封禁）
    Kick {
        #[arg(long = "player-id")]
        player_id: Option<String>,
        #[arg(long = "player-key")]
        player_key: Option<String>,
        #[arg(long = "machine")]
        machine_code: Option<String>,
        #[arg(long = "pig")]
        pig_id: Option<String>,
        #[arg(long = "install")]
        install_id: Option<String>,
        #[arg(long)]
        ip: Option<String>,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long, help = "同时写入永久封禁")]
        ban: bool,
    },
    /// 写封禁
    Ban {
        #[arg(long = "type", value_name = "ip|player|machine|pig|install")]
        kind: String,
        #[arg(long)]
        value: String,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long, value_name = "ISO8601")]
        expires: Option<String>,
        #[arg(long)]
        note: Option<String>,
    },
    /// 解除封禁
    Unban {
        #[arg(long = "type")]
        kind: String,
        #[arg(long)]
        value: String,
    },
    /// 列出封禁
    Banlist {
        #[arg(long = "type")]
        kind: Option<String>,
        #[arg(long)]
        page: Option<u32>,
        #[arg(long)]
        limit: Option<u32>,
    },
    /// 白名单管理
    Whitelist {
        #[command(subcommand)]
        action: WhitelistCommand,
    },
    /// 重读配置/名单
    Reload {
        #[arg(long, value_name = "all|lists|config")]
        scope: Option<String>,
    },
    /// 健康检查
    Health,
    /// 版本
    Version,
}

#[derive(Debug, Subcommand)]
enum WhitelistCommand {
    Add {
        #[arg(long)]
        machine: Option<String>,
        #[arg(long = "player-key")]
        player_key: Option<String>,
        #[arg(long)]
        pig: Option<String>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        note: Option<String>,
        #[arg(long, help = "添加但暂时禁用")]
        disabled: bool,
    },
    Remove {
        #[arg(long)]
        machine: Option<String>,
        #[arg(long = "player-key")]
        player_key: Option<String>,
        #[arg(long)]
        pig: Option<String>,
    },
    List,
}

pub async fn run_admin_cli(argv: &[String]) -> i32 {
    let cli = match AdminCli::try_parse_from(
        std::iter::once("dsh-piggy-room-server admin".to_string()).chain(argv.iter().cloned()),
    ) {
        Ok(cli) => cli,
        Err(error) => {
            return match error.kind() {
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion => {
                    print!("{error}");
                    0
                }
                _ => {
                    eprint!("{error}");
                    2
                }
            }
        }
    };
    let config_path = cli
        .config
        .clone()
        .or_else(|| std::env::var("DSH_PIGGY_CONFIG").ok())
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let mut env = BTreeMap::new();
    if let Ok(value) = std::env::var("DSH_PIGGY_ADMIN_SOCKET") {
        env.insert("DSH_PIGGY_ADMIN_SOCKET".to_string(), value);
    }
    let socket =
        match config::peek_admin_socket(config_path.as_deref(), &env, cli.socket.as_deref()) {
            Ok(path) => path,
            Err(error) => {
                eprintln!("admin: {error}");
                return 2;
            }
        };
    let request = match cli_request(&cli.command) {
        Ok((cmd, args)) => {
            let mut object = Map::new();
            object.insert("id".to_string(), Value::from(1));
            object.insert("cmd".to_string(), Value::String(cmd));
            object.extend(args);
            Value::Object(object)
        }
        Err(error) => {
            eprintln!("admin: {error}");
            return 2;
        }
    };
    let response = match send_request(&socket, &request).await {
        Ok(response) => response,
        Err(error) => {
            eprintln!("admin: {error}");
            return 2;
        }
    };
    if cli.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&response).unwrap_or_else(|_| "{}".to_string())
        );
    } else {
        print_human(&cli.command, &response);
    }
    let response_ok = response.get("ok").and_then(Value::as_bool).unwrap_or(false);
    let health_ok = if matches!(cli.command, AdminCommand::Health) {
        response
            .get("data")
            .and_then(|data| data.get("ok"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    } else {
        true
    };
    if response_ok && health_ok {
        0
    } else {
        1
    }
}

#[derive(Debug, Parser)]
#[command(name = "dsh-piggy-room-server health", disable_version_flag = true)]
struct HealthCli {
    #[arg(long, value_name = "路径")]
    socket: Option<String>,
    #[arg(long, value_name = "文件")]
    config: Option<String>,
    #[arg(long, help = "输出原始 JSON")]
    json: bool,
}

pub async fn run_health_cli(argv: &[String]) -> i32 {
    let cli = match HealthCli::try_parse_from(
        std::iter::once("dsh-piggy-room-server health".to_string()).chain(argv.iter().cloned()),
    ) {
        Ok(cli) => cli,
        Err(error) => {
            return match error.kind() {
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion => {
                    print!("{error}");
                    0
                }
                _ => {
                    eprint!("{error}");
                    2
                }
            }
        }
    };
    let config_path = cli
        .config
        .clone()
        .or_else(|| std::env::var("DSH_PIGGY_CONFIG").ok())
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let mut env = BTreeMap::new();
    if let Ok(value) = std::env::var("DSH_PIGGY_ADMIN_SOCKET") {
        env.insert("DSH_PIGGY_ADMIN_SOCKET".to_string(), value);
    }
    let socket =
        match config::peek_admin_socket(config_path.as_deref(), &env, cli.socket.as_deref()) {
            Ok(path) => path,
            Err(error) => {
                eprintln!("health: {error}");
                return 2;
            }
        };
    let request = json!({"id": 1, "cmd": "health"});
    let response = match send_request(&socket, &request).await {
        Ok(response) => response,
        Err(error) => {
            eprintln!("health: {error}");
            return 2;
        }
    };
    if cli.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&response).unwrap_or_else(|_| "{}".to_string())
        );
    } else {
        print_human(&AdminCommand::Health, &response);
    }
    let ok = response.get("ok").and_then(Value::as_bool).unwrap_or(false)
        && response
            .get("data")
            .and_then(|data| data.get("ok"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
    if ok {
        0
    } else {
        1
    }
}

fn cli_request(command: &AdminCommand) -> Result<(String, Map<String, Value>), String> {
    let mut args = Map::new();
    let cmd = match command {
        AdminCommand::Status => "status",
        AdminCommand::Players { verbose } => {
            args.insert("verbose".to_string(), Value::Bool(*verbose));
            "players"
        }
        AdminCommand::Kick {
            player_id,
            player_key,
            machine_code,
            pig_id,
            install_id,
            ip,
            reason,
            ban,
        } => {
            insert_opt(&mut args, "playerId", player_id);
            insert_opt(&mut args, "playerKey", player_key);
            insert_opt(&mut args, "machineCode", machine_code);
            insert_opt(&mut args, "pigId", pig_id);
            insert_opt(&mut args, "installId", install_id);
            insert_opt(&mut args, "ip", ip);
            insert_opt(&mut args, "reason", reason);
            if *ban {
                args.insert("ban".to_string(), Value::Bool(true));
            }
            "kick"
        }
        AdminCommand::Ban {
            kind,
            value,
            reason,
            expires,
            note,
        } => {
            args.insert("type".to_string(), Value::String(kind.clone()));
            args.insert("value".to_string(), Value::String(value.clone()));
            insert_opt(&mut args, "reason", reason);
            insert_opt(&mut args, "expiresAt", expires);
            insert_opt(&mut args, "note", note);
            "ban"
        }
        AdminCommand::Unban { kind, value } => {
            args.insert("type".to_string(), Value::String(kind.clone()));
            args.insert("value".to_string(), Value::String(value.clone()));
            "unban"
        }
        AdminCommand::Banlist { kind, page, limit } => {
            insert_opt(&mut args, "type", kind);
            if let Some(page) = page {
                args.insert("page".to_string(), Value::from(*page));
            }
            if let Some(limit) = limit {
                args.insert("limit".to_string(), Value::from(*limit));
            }
            "banlist"
        }
        AdminCommand::Whitelist { action } => {
            let (action_name, entry) = match action {
                WhitelistCommand::Add {
                    machine,
                    player_key,
                    pig,
                    name,
                    note,
                    disabled,
                } => {
                    let mut entry = Map::new();
                    insert_opt(&mut entry, "machineCode", machine);
                    insert_opt(&mut entry, "playerKey", player_key);
                    insert_opt(&mut entry, "pigId", pig);
                    insert_opt(&mut entry, "name", name);
                    insert_opt(&mut entry, "note", note);
                    if *disabled {
                        entry.insert("enabled".to_string(), Value::Bool(false));
                    }
                    ("add", Some(Value::Object(entry)))
                }
                WhitelistCommand::Remove {
                    machine,
                    player_key,
                    pig,
                } => {
                    let mut entry = Map::new();
                    insert_opt(&mut entry, "machineCode", machine);
                    insert_opt(&mut entry, "playerKey", player_key);
                    insert_opt(&mut entry, "pigId", pig);
                    if entry.is_empty() {
                        return Err(
                            "whitelist remove 至少需要 --machine/--player-key/--pig".to_string()
                        );
                    }
                    ("remove", Some(Value::Object(entry)))
                }
                WhitelistCommand::List => ("list", None),
            };
            args.insert("action".to_string(), Value::String(action_name.to_string()));
            if let Some(entry) = entry {
                args.insert("entry".to_string(), entry);
            }
            "whitelist"
        }
        AdminCommand::Reload { scope } => {
            insert_opt(&mut args, "scope", scope);
            "reload"
        }
        AdminCommand::Health => "health",
        AdminCommand::Version => "version",
    };
    Ok((cmd.to_string(), args))
}

fn insert_opt(map: &mut Map<String, Value>, key: &str, value: &Option<String>) {
    if let Some(value) = value {
        map.insert(key.to_string(), Value::String(value.clone()));
    }
}

async fn send_request(socket: &Path, request: &Value) -> Result<Value, String> {
    let connect = tokio::time::timeout(Duration::from_secs(5), UnixStream::connect(socket));
    let stream = connect
        .await
        .map_err(|_| format!("连接 admin socket 超时：{}", socket.display()))?
        .map_err(|error| format!("连接 admin socket {} 失败：{error}", socket.display()))?;
    let (mut reader, mut writer) = stream.into_split();
    let mut line =
        serde_json::to_vec(request).map_err(|error| format!("请求序列化失败：{error}"))?;
    line.push(b'\n');
    tokio::time::timeout(Duration::from_secs(5), writer.write_all(&line))
        .await
        .map_err(|_| "写 admin socket 超时".to_string())?
        .map_err(|error| format!("写 admin socket 失败：{error}"))?;
    let response = tokio::time::timeout(
        Duration::from_secs(5),
        read_line_limited(&mut reader, MAX_ADMIN_LINE),
    )
    .await
    .map_err(|_| "读 admin socket 超时".to_string())?
    .map_err(|error| format!("读 admin socket 失败：{error}"))?
    .ok_or_else(|| "admin socket 提前关闭".to_string())?;
    serde_json::from_slice(&response).map_err(|error| format!("响应不是合法 JSON：{error}"))
}

fn print_human(command: &AdminCommand, response: &Value) {
    let ok = response.get("ok").and_then(Value::as_bool).unwrap_or(false);
    if !ok {
        let reason = response
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or("error");
        let message = response
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("");
        eprintln!("错误 [{reason}] {message}");
        return;
    }
    let Some(data) = response.get("data") else {
        println!("ok");
        return;
    };
    match command {
        AdminCommand::Status => print_object(data),
        AdminCommand::Players { verbose } => {
            let players = data
                .get("players")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if players.is_empty() {
                println!("当前没有玩家");
            }
            for player in players {
                if *verbose {
                    println!("{}", serde_json::to_string(&player).unwrap_or_default());
                } else {
                    println!(
                        "{}  {}",
                        player
                            .get("playerId")
                            .and_then(Value::as_str)
                            .unwrap_or("-"),
                        player.get("name").and_then(Value::as_str).unwrap_or("-")
                    );
                }
            }
        }
        AdminCommand::Banlist { .. } => {
            let entries = data
                .get("entries")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            for entry in entries {
                println!(
                    "[{}] {}  reason={}  expires={}",
                    entry.get("type").and_then(Value::as_str).unwrap_or("-"),
                    entry.get("value").and_then(Value::as_str).unwrap_or("-"),
                    entry.get("reason").and_then(Value::as_str).unwrap_or("-"),
                    entry
                        .get("expiresAt")
                        .and_then(Value::as_str)
                        .unwrap_or("permanent"),
                );
            }
            println!(
                "共 {} 条（第 {} 页）",
                data.get("total").and_then(Value::as_u64).unwrap_or(0),
                data.get("page").and_then(Value::as_u64).unwrap_or(1)
            );
        }
        AdminCommand::Whitelist {
            action: WhitelistCommand::List,
        } => {
            let entries = data
                .get("entries")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if entries.is_empty() {
                println!("白名单为空");
            }
            for entry in entries {
                println!(
                    "machine={} playerKey={} pigId={} name={} enabled={}",
                    entry
                        .get("machineCode")
                        .and_then(Value::as_str)
                        .unwrap_or("-"),
                    entry
                        .get("playerKey")
                        .and_then(Value::as_str)
                        .unwrap_or("-"),
                    entry.get("pigId").and_then(Value::as_str).unwrap_or("-"),
                    entry.get("name").and_then(Value::as_str).unwrap_or("-"),
                    entry
                        .get("enabled")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                );
            }
        }
        AdminCommand::Health => {
            let checks = data.get("checks").cloned().unwrap_or(Value::Null);
            print_object(&checks);
            if !data.get("ok").and_then(Value::as_bool).unwrap_or(false) {
                eprintln!("健康检查未通过");
            }
        }
        AdminCommand::Version => print_object(data),
        _ => println!("{}", serde_json::to_string_pretty(data).unwrap_or_default()),
    }
}

fn print_object(value: &Value) {
    match value {
        Value::Object(map) => {
            for (key, item) in map {
                match item {
                    Value::Object(_) | Value::Array(_) => {
                        println!("{key}: {}", serde_json::to_string(item).unwrap_or_default())
                    }
                    _ => println!("{key}: {item}"),
                }
            }
        }
        _ => println!(
            "{}",
            serde_json::to_string_pretty(value).unwrap_or_default()
        ),
    }
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, ModerationConfig};
    use crate::moderation::Ipv4Cidr;
    use crate::moderation::{JoinIdentity, ModerationCounts, ModerationPaths};
    use std::sync::atomic::AtomicU64;
    use std::sync::Mutex;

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

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    struct TestRoom {
        kicks: Mutex<Vec<KickTarget>>,
    }

    impl AdminRoom for TestRoom {
        fn status(&self) -> RoomStatus {
            RoomStatus {
                code: Some("7K2M".to_string()),
                persistent: true,
                players: 1,
                max_players: 32,
                closing: false,
            }
        }

        fn players(&self) -> Vec<PlayerRecord> {
            vec![PlayerRecord {
                player_id: Some("p1".to_string()),
                name: Some("小明".to_string()),
                machine_code: Some("MC-1234".to_string()),
                ..Default::default()
            }]
        }

        fn kick(
            &self,
            target: &KickTarget,
            _reason: Option<&str>,
        ) -> Result<KickOutcome, AdminFailure> {
            self.kicks.lock().unwrap().push(target.clone());
            Ok(KickOutcome {
                matched: 1,
                already_left: false,
            })
        }
    }

    struct TestReloader;

    impl ReloadHandler for TestReloader {
        fn reload(&self) -> Result<Vec<String>, String> {
            Ok(vec!["limits".to_string()])
        }
    }

    fn service(temp: &TempDir) -> (AdminService, Arc<TestRoom>) {
        let mut config = Config::default();
        config.moderation = ModerationConfig {
            data_dir: temp.0.display().to_string(),
            ..Default::default()
        };
        config.admin.audit_log = temp.path("audit.log").display().to_string();
        config.normalize();
        let store =
            Arc::new(ModerationStore::load(ModerationPaths::new(&temp.0)).expect("moderation"));
        let audit = Arc::new(AuditLog::open(temp.path("audit.log"), 1_000_000, 30).expect("audit"));
        let room = Arc::new(TestRoom {
            kicks: Mutex::new(Vec::new()),
        });
        let service = AdminService::new(
            Arc::new(RwLock::new(config)),
            store,
            audit,
            room.clone(),
            Some(Arc::new(TestReloader)),
            temp.path("admin.sock"),
        );
        (service, room)
    }

    fn service_request(service: &AdminService, value: Value) -> Value {
        service.handle_value(value, None)
    }

    #[test]
    fn status_reports_room_and_counts() {
        let temp = TempDir::new("admin-status");
        let (service, _) = service(&temp);
        let response = service_request(&service, json!({"id": 1, "cmd": "status"}));
        assert_eq!(response["ok"], true);
        assert_eq!(response["id"], 1);
        assert_eq!(response["data"]["room"], "7K2M");
        assert_eq!(response["data"]["players"], 1);
        assert_eq!(response["data"]["whitelist"], "off");
    }

    #[test]
    fn ban_list_unban_roundtrip_audits() {
        let temp = TempDir::new("admin-ban");
        let (service, _) = service(&temp);
        let response = service_request(
            &service,
            json!({"id": 2, "cmd": "ban", "type": "machine", "value": "mc-abcd", "reason": "grief"}),
        );
        assert_eq!(response["ok"], true, "{response}");
        assert_eq!(response["data"]["ban"]["value"], "MC-ABCD");

        let response = service_request(
            &service,
            json!({"id": 3, "cmd": "banlist", "type": "machine"}),
        );
        assert_eq!(response["data"]["total"], 1);

        let response = service_request(
            &service,
            json!({"id": 4, "cmd": "unban", "type": "machine", "value": "MC-ABCD"}),
        );
        assert_eq!(response["data"]["removed"], true);
        let response = service_request(&service, json!({"id": 5, "cmd": "banlist"}));
        assert_eq!(response["data"]["total"], 0);

        let audit = std::fs::read_to_string(temp.path("audit.log")).expect("audit");
        assert!(audit.contains("\"event\":\"ban\""));
        assert!(audit.contains("\"event\":\"unban\""));
    }

    #[test]
    fn ban_without_reason_is_rejected() {
        let temp = TempDir::new("admin-ban-reason");
        let (service, _) = service(&temp);
        let response = service_request(
            &service,
            json!({"id": 1, "cmd": "ban", "type": "ip", "value": "203.0.113.7"}),
        );
        assert_eq!(response["ok"], false);
        assert_eq!(response["reason"], "reason-required");
    }

    #[test]
    fn whitelist_add_list_remove() {
        let temp = TempDir::new("admin-whitelist");
        let (service, _) = service(&temp);
        let response = service_request(
            &service,
            json!({
                "id": 1,
                "cmd": "whitelist",
                "action": "add",
                "entry": {"machineCode": "mc-1234", "name": "小明"}
            }),
        );
        assert_eq!(response["ok"], true, "{response}");
        assert_eq!(response["data"]["created"], true);

        let response = service_request(
            &service,
            json!({"id": 2, "cmd": "whitelist", "action": "list"}),
        );
        assert_eq!(response["data"]["entries"].as_array().unwrap().len(), 1);

        let response = service_request(
            &service,
            json!({
                "id": 3,
                "cmd": "whitelist",
                "action": "remove",
                "entry": {"machineCode": "MC-1234"}
            }),
        );
        assert_eq!(response["data"]["removed"], 1);
    }

    #[test]
    fn kick_calls_room_trait_and_unknown_command_fails() {
        let temp = TempDir::new("admin-kick");
        let (service, room) = service(&temp);
        let response = service_request(
            &service,
            json!({"id": 1, "cmd": "kick", "playerId": "p1", "reason": "spam"}),
        );
        assert_eq!(response["ok"], true, "{response}");
        assert_eq!(response["data"]["matched"], 1);
        assert_eq!(room.kicks.lock().unwrap().len(), 1);

        let response = service_request(&service, json!({"id": 2, "cmd": "rm -rf"}));
        assert_eq!(response["reason"], "unknown-command");
    }

    #[test]
    fn reload_reports_changes() {
        let temp = TempDir::new("admin-reload");
        let (service, _) = service(&temp);
        let response = service_request(&service, json!({"id": 1, "cmd": "reload"}));
        assert_eq!(response["ok"], true, "{response}");
        let changed = response["data"]["changed"].as_array().unwrap();
        assert!(changed.iter().any(|value| value == "limits"));
    }

    #[test]
    fn health_checks_data_dir_and_audit() {
        let temp = TempDir::new("admin-health");
        let (service, _) = service(&temp);
        let response = service_request(&service, json!({"id": 1, "cmd": "health"}));
        assert_eq!(response["ok"], true, "{response}");
        assert_eq!(response["data"]["checks"]["dataDir"]["ok"], true);
        assert_eq!(response["data"]["checks"]["audit"]["ok"], true);
    }

    #[test]
    fn cli_request_shapes() {
        let (cmd, args) = cli_request(&AdminCommand::Ban {
            kind: "machine".to_string(),
            value: "MC-1".to_string(),
            reason: Some("x".to_string()),
            expires: Some("2027-01-01T00:00:00Z".to_string()),
            note: None,
        })
        .unwrap();
        assert_eq!(cmd, "ban");
        assert_eq!(args["expiresAt"], "2027-01-01T00:00:00Z");

        let (cmd, args) = cli_request(&AdminCommand::Whitelist {
            action: WhitelistCommand::Add {
                machine: Some("MC-1".to_string()),
                player_key: None,
                pig: None,
                name: Some("小明".to_string()),
                note: None,
                disabled: true,
            },
        })
        .unwrap();
        assert_eq!(cmd, "whitelist");
        assert_eq!(args["entry"]["enabled"], false);
    }

    #[tokio::test]
    async fn socket_protocol_and_mode() {
        let temp = TempDir::new("admin-socket");
        let (service, _) = service(&temp);
        // Unix socket 路径上限 108 字节；测试用短的相对路径，避免长 worktree 路径。
        let socket = PathBuf::from(format!(
            "target/admin-socket-{}-{}.sock",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let server = AdminServer::start(
            Arc::new(service),
            AdminServerOptions {
                socket_path: socket.clone(),
                socket_mode: 0o660,
                socket_group: None,
            },
        )
        .await
        .expect("start admin");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&socket).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o660);
        }

        let response = send_request(&socket, &json!({"id": 9, "cmd": "status"}))
            .await
            .expect("request");
        assert_eq!(response["ok"], true);
        assert_eq!(response["id"], 9);

        // 同一连接：坏 JSON 之后还能继续。
        let stream = UnixStream::connect(&socket).await.expect("connect");
        let (mut reader, mut writer) = stream.into_split();
        writer.write_all(b"not json\n").await.unwrap();
        let line = read_line_limited(&mut reader, MAX_ADMIN_LINE)
            .await
            .unwrap()
            .unwrap();
        let response: Value = serde_json::from_slice(&line).unwrap();
        assert_eq!(response["reason"], "bad-request");
        writer
            .write_all(b"{\"id\":2,\"cmd\":\"version\"}\n")
            .await
            .unwrap();
        let line = read_line_limited(&mut reader, MAX_ADMIN_LINE)
            .await
            .unwrap()
            .unwrap();
        let response: Value = serde_json::from_slice(&line).unwrap();
        assert_eq!(response["ok"], true);

        server.close().await;
        assert!(!socket.exists());
    }

    #[test]
    fn cidr_helper_available_for_config() {
        assert!(Ipv4Cidr::parse("127.0.0.1/32")
            .unwrap()
            .contains("127.0.0.1".parse().unwrap()));
        assert_eq!(ModerationCounts::default().whitelist, 0);
        let _ = JoinIdentity::default();
    }
}
