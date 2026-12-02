//! 审核名单：白名单、玩家/机器/IP 封禁、原子写、reload 与过期清理。
//!
//! 文件固定在 `moderation.data_dir` 下，schema 版本 1。启动解析失败拒绝启动；
//! 运行时 reload 失败保留上一版（先完整解析，再整体替换）。

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::RwLock;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::{ModerationConfig, WhitelistMatch, WhitelistMode};
use crate::util::{format_timestamp, iso8601_now, now_ms};

pub const SCHEMA_VERSION: u32 = 1;
pub const MAX_ENTRIES: usize = 10_000;
pub const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_REASON: usize = 200;
const MAX_NOTE: usize = 200;
const MAX_NAME: usize = 64;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

// ---------------------------------------------------------------------------
// IPv4 CIDR
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Ipv4Cidr {
    network: u32,
    prefix: u8,
}

impl Ipv4Cidr {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("CIDR 不能为空".to_string());
        }
        let (address, prefix) = match trimmed.split_once('/') {
            Some((address, prefix)) => (address, prefix),
            None => (trimmed, "32"),
        };
        if address.contains(':') {
            return Err("MVP 只支持 IPv4 CIDR（IPv6 为 Phase 2）".to_string());
        }
        let address: Ipv4Addr = address
            .parse()
            .map_err(|_| format!("不是合法的 IPv4 地址：{address}"))?;
        let prefix: u8 = prefix
            .parse()
            .map_err(|_| format!("不是合法的 CIDR 前缀：{prefix}"))?;
        if prefix > 32 {
            return Err(format!("CIDR 前缀必须在 0–32：{raw}"));
        }
        let mask = prefix_mask(prefix);
        Ok(Self {
            network: u32::from(address) & mask,
            prefix,
        })
    }

    pub fn contains(&self, address: IpAddr) -> bool {
        match address {
            IpAddr::V4(address) => (u32::from(address) & prefix_mask(self.prefix)) == self.network,
            IpAddr::V6(_) => false,
        }
    }

    pub fn prefix(&self) -> u8 {
        self.prefix
    }

    pub fn canonical(&self) -> String {
        format!("{}/{}", Ipv4Addr::from(self.network), self.prefix)
    }
}

impl std::fmt::Display for Ipv4Cidr {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.canonical())
    }
}

fn prefix_mask(prefix: u8) -> u32 {
    if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - u32::from(prefix))
    }
}

// ---------------------------------------------------------------------------
// ISO-8601 UTC 时间
// ---------------------------------------------------------------------------

/// 只接受 `YYYY-MM-DDTHH:MM:SS[.fff]Z` 或等价的 `+00:00`。
pub fn parse_iso8601_ms(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    let text = trimmed
        .strip_suffix('Z')
        .or_else(|| trimmed.strip_suffix("+00:00"))?;
    let (date, time) = text.split_once('T')?;
    let mut date_parts = date.split('-');
    let year: i64 = date_parts.next()?.parse().ok()?;
    let month: u32 = date_parts.next()?.parse().ok()?;
    let day: u32 = date_parts.next()?.parse().ok()?;
    if date_parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (hms, fraction) = match time.split_once('.') {
        Some((hms, fraction)) => (hms, Some(fraction)),
        None => (time, None),
    };
    let mut time_parts = hms.split(':');
    let hour: u32 = time_parts.next()?.parse().ok()?;
    let minute: u32 = time_parts.next()?.parse().ok()?;
    let second: u32 = time_parts.next()?.parse().ok()?;
    if time_parts.next().is_some() || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let millis = match fraction {
        Some(fraction) if !fraction.is_empty() && fraction.len() <= 9 => {
            let mut digits = fraction.to_string();
            while digits.len() < 3 {
                digits.push('0');
            }
            digits[..3].parse::<u64>().ok()?
        }
        Some(_) => return None,
        None => 0,
    };
    let days = days_from_civil(year, month, day);
    let seconds = days
        .checked_mul(86_400)?
        .checked_add(i64::from(hour) * 3_600 + i64::from(minute) * 60 + i64::from(second))?;
    if seconds < 0 {
        return None;
    }
    u64::try_from(seconds)
        .ok()?
        .checked_mul(1_000)?
        .checked_add(millis)
}

/// Howard Hinnant 的 `days_from_civil`。
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month = i64::from(month);
    let day = i64::from(day);
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn expires_active(expires_at: Option<&str>, now: u64) -> bool {
    match expires_at {
        None => true,
        // schema 校验已经拒绝非法时间；万一内部出现非法值，按“仍生效”处理，失败关闭。
        Some(raw) => parse_iso8601_ms(raw)
            .map(|value| value > now)
            .unwrap_or(true),
    }
}

// ---------------------------------------------------------------------------
// 名单 schema
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum BanKind {
    Ip,
    Player,
    Machine,
    Pig,
    Install,
}

impl BanKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ip => "ip",
            Self::Player => "player",
            Self::Machine => "machine",
            Self::Pig => "pig",
            Self::Install => "install",
        }
    }

    pub fn is_ip(&self) -> bool {
        matches!(self, Self::Ip)
    }
}

impl std::fmt::Display for BanKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for BanKind {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "ip" => Ok(Self::Ip),
            "player" => Ok(Self::Player),
            "machine" => Ok(Self::Machine),
            "pig" => Ok(Self::Pig),
            "install" => Ok(Self::Install),
            _ => Err("type 必须是 ip、player、machine、pig 或 install".to_string()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct WhitelistEntry {
    pub player_key: Option<String>,
    pub machine_code: Option<String>,
    pub pig_id: Option<String>,
    pub name: Option<String>,
    pub note: Option<String>,
    pub enabled: bool,
    pub added_at: Option<String>,
    pub added_by: Option<String>,
}

impl Default for WhitelistEntry {
    fn default() -> Self {
        Self {
            player_key: None,
            machine_code: None,
            pig_id: None,
            name: None,
            note: None,
            enabled: true,
            added_at: None,
            added_by: None,
        }
    }
}

impl WhitelistEntry {
    fn normalize(mut self) -> Result<Self, String> {
        self.player_key = normalize_optional(self.player_key, normalize_player_key, "playerKey")?;
        self.machine_code =
            normalize_optional(self.machine_code, normalize_machine_code, "machineCode")?;
        self.pig_id = normalize_optional(self.pig_id, normalize_pig_id, "pigId")?;
        if self.player_key.is_none() && self.machine_code.is_none() && self.pig_id.is_none() {
            return Err("白名单条目至少需要 playerKey、machineCode 或 pigId 之一".to_string());
        }
        self.name = self.name.map(|value| sanitize_display(&value, MAX_NAME));
        self.note = self.note.map(|value| sanitize_display(&value, MAX_NOTE));
        if let Some(added_at) = &self.added_at {
            if parse_iso8601_ms(added_at).is_none() {
                return Err(format!("addedAt 不是合法 UTC 时间：{added_at}"));
            }
        }
        self.added_by = self
            .added_by
            .map(|value| sanitize_display(&value, MAX_NOTE));
        Ok(self)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct BanEntry {
    #[serde(rename = "type")]
    pub kind: BanKind,
    pub value: String,
    pub reason: String,
    pub created_at: String,
    pub expires_at: Option<String>,
    pub created_by: Option<String>,
    pub note: String,
}

impl Default for BanEntry {
    fn default() -> Self {
        Self {
            kind: BanKind::Player,
            value: String::new(),
            reason: String::new(),
            created_at: String::new(),
            expires_at: None,
            created_by: None,
            note: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct IpBanEntry {
    pub cidr: String,
    pub reason: String,
    pub created_at: String,
    pub expires_at: Option<String>,
    pub created_by: Option<String>,
    pub note: String,
}

impl Default for IpBanEntry {
    fn default() -> Self {
        Self {
            cidr: String::new(),
            reason: String::new(),
            created_at: String::new(),
            expires_at: None,
            created_by: None,
            note: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
struct WhitelistFile {
    version: u32,
    updated_at: Option<String>,
    entries: Vec<WhitelistEntry>,
}

impl Default for WhitelistFile {
    fn default() -> Self {
        Self {
            version: SCHEMA_VERSION,
            updated_at: None,
            entries: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
struct BanFile {
    version: u32,
    updated_at: Option<String>,
    entries: Vec<BanEntry>,
}

impl Default for BanFile {
    fn default() -> Self {
        Self {
            version: SCHEMA_VERSION,
            updated_at: None,
            entries: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
struct IpBanFile {
    version: u32,
    updated_at: Option<String>,
    entries: Vec<IpBanEntry>,
}

impl Default for IpBanFile {
    fn default() -> Self {
        Self {
            version: SCHEMA_VERSION,
            updated_at: None,
            entries: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BanView {
    #[serde(rename = "type")]
    pub kind: BanKind,
    pub value: String,
    pub reason: String,
    pub created_at: String,
    pub expires_at: Option<String>,
    pub created_by: Option<String>,
    pub note: String,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModerationCounts {
    pub whitelist: usize,
    pub banned_players: usize,
    pub banned_machines: usize,
    pub banned_ips: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReloadOutcome {
    pub changed: Vec<String>,
    pub counts: ModerationCounts,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JoinIdentity {
    pub player_key: Option<String>,
    pub machine_code: Option<String>,
    pub pig_id: Option<String>,
    pub install_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinRejectReason {
    BannedIp,
    BannedPlayer,
    BannedMachine,
    NotWhitelisted,
    IdentityRequired,
}

impl JoinRejectReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::BannedIp => "banned-ip",
            Self::BannedPlayer => "banned-player",
            Self::BannedMachine => "banned-machine",
            Self::NotWhitelisted => "not-whitelisted",
            Self::IdentityRequired => "identity-required",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinDecision {
    Allow,
    Reject(JoinRejectReason),
}

impl JoinDecision {
    pub fn is_allowed(&self) -> bool {
        matches!(self, Self::Allow)
    }

    pub fn reason(&self) -> Option<&'static str> {
        match self {
            Self::Allow => None,
            Self::Reject(reason) => Some(reason.as_str()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct NewBan {
    pub kind: BanKind,
    pub value: String,
    pub reason: String,
    pub expires_at: Option<String>,
    pub created_by: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct NewWhitelistEntry {
    pub player_key: Option<String>,
    pub machine_code: Option<String>,
    pub pig_id: Option<String>,
    pub name: Option<String>,
    pub note: Option<String>,
    pub enabled: Option<bool>,
    pub added_by: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct WhitelistQuery {
    pub player_key: Option<String>,
    pub machine_code: Option<String>,
    pub pig_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WhitelistChange {
    pub created: bool,
    pub entry: WhitelistEntry,
}

#[derive(Debug, Clone)]
pub struct ModerationPaths {
    pub data_dir: PathBuf,
    pub whitelist: PathBuf,
    pub banned_players: PathBuf,
    pub banned_machines: PathBuf,
    pub banned_ips: PathBuf,
}

impl ModerationPaths {
    pub fn new(data_dir: impl AsRef<Path>) -> Self {
        let data_dir = data_dir.as_ref().to_path_buf();
        Self {
            whitelist: data_dir.join("whitelist.json"),
            banned_players: data_dir.join("banned-players.json"),
            banned_machines: data_dir.join("banned-machines.json"),
            banned_ips: data_dir.join("banned-ips.json"),
            data_dir,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileHashes {
    whitelist: [u8; 32],
    banned_players: [u8; 32],
    banned_machines: [u8; 32],
    banned_ips: [u8; 32],
}

#[derive(Debug)]
struct State {
    whitelist: WhitelistFile,
    banned_players: BanFile,
    banned_machines: BanFile,
    banned_ips: IpBanFile,
    hashes: FileHashes,
}

#[derive(Debug)]
pub struct ModerationStore {
    paths: ModerationPaths,
    state: RwLock<State>,
}

impl ModerationStore {
    pub fn load(paths: ModerationPaths) -> Result<Self, String> {
        let state = read_state(&paths)?;
        Ok(Self {
            paths,
            state: RwLock::new(state),
        })
    }

    pub fn paths(&self) -> &ModerationPaths {
        &self.paths
    }

    pub fn counts(&self) -> ModerationCounts {
        let state = self.state.read().expect("moderation lock");
        counts_locked(&state)
    }

    /// 重新读取四份文件；任一失败时不替换内存状态（保留上一版）。
    pub fn reload(&self) -> Result<ReloadOutcome, String> {
        let next = read_state(&self.paths)?;
        let mut state = self.state.write().expect("moderation lock");
        let mut changed = Vec::new();
        if next.hashes.whitelist != state.hashes.whitelist {
            changed.push("whitelist".to_string());
        }
        if next.hashes.banned_players != state.hashes.banned_players {
            changed.push("banned-players".to_string());
        }
        if next.hashes.banned_machines != state.hashes.banned_machines {
            changed.push("banned-machines".to_string());
        }
        if next.hashes.banned_ips != state.hashes.banned_ips {
            changed.push("banned-ips".to_string());
        }
        let counts = counts_locked(&next);
        *state = next;
        Ok(ReloadOutcome { changed, counts })
    }

    /// 只检查 IP 封禁；join 在读取 body 前先调用，尽早拒绝。
    pub fn is_ip_banned(&self, ip: IpAddr) -> bool {
        let now = now_ms();
        let state = self.state.read().expect("moderation lock");
        state.banned_ips.entries.iter().any(|entry| {
            expires_active(entry.expires_at.as_deref(), now)
                && Ipv4Cidr::parse(&entry.cidr)
                    .map(|cidr| cidr.contains(ip))
                    .unwrap_or(false)
        })
    }

    /// 判定顺序：IP 封禁 -> playerKey -> machineCode -> pigId/installId -> 白名单。
    /// 封禁永远优先于白名单。
    pub fn check_join(
        &self,
        mode: WhitelistMode,
        whitelist_match: WhitelistMatch,
        ip: Option<IpAddr>,
        identity: &JoinIdentity,
    ) -> JoinDecision {
        let now = now_ms();
        let player_key = identity
            .player_key
            .as_deref()
            .and_then(|raw| normalize_player_key(raw).ok());
        let machine_code = identity
            .machine_code
            .as_deref()
            .and_then(|raw| normalize_machine_code(raw).ok());
        let pig_id = identity
            .pig_id
            .as_deref()
            .and_then(|raw| normalize_pig_id(raw).ok());
        let install_id = identity
            .install_id
            .as_deref()
            .and_then(|raw| normalize_install_id(raw).ok());

        let state = self.state.read().expect("moderation lock");

        if let Some(ip) = ip {
            if state.banned_ips.entries.iter().any(|entry| {
                expires_active(entry.expires_at.as_deref(), now)
                    && Ipv4Cidr::parse(&entry.cidr)
                        .map(|cidr| cidr.contains(ip))
                        .unwrap_or(false)
            }) {
                return JoinDecision::Reject(JoinRejectReason::BannedIp);
            }
        }

        if player_key.as_deref().is_some_and(|key| {
            state.banned_players.entries.iter().any(|entry| {
                entry.kind == BanKind::Player
                    && expires_active(entry.expires_at.as_deref(), now)
                    && entry.value == key
            })
        }) {
            return JoinDecision::Reject(JoinRejectReason::BannedPlayer);
        }

        if machine_code.as_deref().is_some_and(|code| {
            state.banned_machines.entries.iter().any(|entry| {
                expires_active(entry.expires_at.as_deref(), now) && entry.value == code
            })
        }) {
            return JoinDecision::Reject(JoinRejectReason::BannedMachine);
        }

        let banned_player = pig_id.as_deref().is_some_and(|pig| {
            state.banned_players.entries.iter().any(|entry| {
                entry.kind == BanKind::Pig
                    && expires_active(entry.expires_at.as_deref(), now)
                    && entry.value == pig
            })
        }) || install_id.as_deref().is_some_and(|install| {
            state.banned_players.entries.iter().any(|entry| {
                entry.kind == BanKind::Install
                    && expires_active(entry.expires_at.as_deref(), now)
                    && entry.value == install
            })
        });
        if banned_player {
            return JoinDecision::Reject(JoinRejectReason::BannedPlayer);
        }

        if mode == WhitelistMode::Off {
            return JoinDecision::Allow;
        }
        if whitelist_match == WhitelistMatch::Player && player_key.is_none() {
            return JoinDecision::Reject(JoinRejectReason::IdentityRequired);
        }

        let matched = state
            .whitelist
            .entries
            .iter()
            .filter(|entry| entry.enabled)
            .any(|entry| match whitelist_match {
                WhitelistMatch::Player => {
                    player_key.is_some() && entry.player_key.as_deref() == player_key.as_deref()
                }
                WhitelistMatch::Machine => {
                    (machine_code.is_some()
                        && entry.machine_code.as_deref() == machine_code.as_deref())
                        || (player_key.is_some()
                            && entry.player_key.as_deref() == player_key.as_deref())
                }
                WhitelistMatch::Any => {
                    (player_key.is_some() && entry.player_key.as_deref() == player_key.as_deref())
                        || (machine_code.is_some()
                            && entry.machine_code.as_deref() == machine_code.as_deref())
                        || (pig_id.is_some() && entry.pig_id.as_deref() == pig_id.as_deref())
                }
            });

        if matched {
            JoinDecision::Allow
        } else {
            JoinDecision::Reject(JoinRejectReason::NotWhitelisted)
        }
    }

    pub fn add_ban(&self, ban: NewBan) -> Result<BanView, String> {
        let now = now_ms();
        let reason = validate_reason(&ban.reason)?;
        let note = sanitize_display(&ban.note.unwrap_or_default(), MAX_NOTE);
        let expires_at = validate_expires(ban.expires_at.as_deref(), now)?;
        let created_by = ban.created_by.clone();
        let created_at = iso8601_now();
        let value = normalize_ban_value(ban.kind, &ban.value)?;

        let mut state = self.state.write().expect("moderation lock");
        match ban.kind {
            BanKind::Ip => {
                let cidr = Ipv4Cidr::parse(&value)?;
                if cidr.prefix() == 0 {
                    return Err("禁止封 0.0.0.0/0（会封掉所有玩家）".to_string());
                }
                let mut next = state.banned_ips.clone();
                let exists = next
                    .entries
                    .iter()
                    .any(|entry| entry.cidr == cidr.canonical());
                if !exists && next.entries.len() >= MAX_ENTRIES {
                    return Err(format!("banned-ips.json 最多 {MAX_ENTRIES} 条"));
                }
                next.updated_at = Some(created_at.clone());
                let entry = IpBanEntry {
                    cidr: cidr.canonical(),
                    reason: reason.clone(),
                    created_at: created_at.clone(),
                    expires_at: expires_at.clone(),
                    created_by: created_by.clone(),
                    note: note.clone(),
                };
                upsert_ip_ban(&mut next, entry.clone());
                atomic_write_json(&self.paths.banned_ips, &next)?;
                let view = ip_ban_view(&entry, now);
                state.banned_ips = next;
                state.hashes.banned_ips = hash_json(&state.banned_ips)?;
                Ok(view)
            }
            BanKind::Machine => {
                let mut next = state.banned_machines.clone();
                let exists = next
                    .entries
                    .iter()
                    .any(|entry| entry.kind == BanKind::Machine && entry.value == value);
                if !exists && next.entries.len() >= MAX_ENTRIES {
                    return Err(format!("banned-machines.json 最多 {MAX_ENTRIES} 条"));
                }
                next.updated_at = Some(created_at.clone());
                let entry = BanEntry {
                    kind: BanKind::Machine,
                    value: value.clone(),
                    reason: reason.clone(),
                    created_at: created_at.clone(),
                    expires_at: expires_at.clone(),
                    created_by: created_by.clone(),
                    note: note.clone(),
                };
                upsert_ban(&mut next, entry.clone());
                atomic_write_json(&self.paths.banned_machines, &next)?;
                state.banned_machines = next;
                state.hashes.banned_machines = hash_json(&state.banned_machines)?;
                Ok(ban_view(&entry, now))
            }
            BanKind::Player | BanKind::Pig | BanKind::Install => {
                let mut next = state.banned_players.clone();
                let exists = next
                    .entries
                    .iter()
                    .any(|entry| entry.kind == ban.kind && entry.value == value);
                if !exists && next.entries.len() >= MAX_ENTRIES {
                    return Err(format!("banned-players.json 最多 {MAX_ENTRIES} 条"));
                }
                next.updated_at = Some(created_at.clone());
                let entry = BanEntry {
                    kind: ban.kind,
                    value: value.clone(),
                    reason: reason.clone(),
                    created_at: created_at.clone(),
                    expires_at: expires_at.clone(),
                    created_by: created_by.clone(),
                    note: note.clone(),
                };
                upsert_ban(&mut next, entry.clone());
                atomic_write_json(&self.paths.banned_players, &next)?;
                state.banned_players = next;
                state.hashes.banned_players = hash_json(&state.banned_players)?;
                Ok(ban_view(&entry, now))
            }
        }
    }

    pub fn remove_ban(&self, kind: BanKind, value: &str) -> Result<bool, String> {
        let normalized = normalize_ban_value(kind, value)?;
        let mut state = self.state.write().expect("moderation lock");
        match kind {
            BanKind::Ip => {
                let target = Ipv4Cidr::parse(&normalized)?.canonical();
                let mut next = state.banned_ips.clone();
                let before = next.entries.len();
                next.entries.retain(|entry| {
                    Ipv4Cidr::parse(&entry.cidr)
                        .map(|cidr| cidr.canonical() != target)
                        .unwrap_or(true)
                });
                if next.entries.len() == before {
                    return Ok(false);
                }
                next.updated_at = Some(iso8601_now());
                atomic_write_json(&self.paths.banned_ips, &next)?;
                state.banned_ips = next;
                state.hashes.banned_ips = hash_json(&state.banned_ips)?;
            }
            BanKind::Machine => {
                let mut next = state.banned_machines.clone();
                let before = next.entries.len();
                next.entries
                    .retain(|entry| !(entry.kind == BanKind::Machine && entry.value == normalized));
                if next.entries.len() == before {
                    return Ok(false);
                }
                next.updated_at = Some(iso8601_now());
                atomic_write_json(&self.paths.banned_machines, &next)?;
                state.banned_machines = next;
                state.hashes.banned_machines = hash_json(&state.banned_machines)?;
            }
            BanKind::Player | BanKind::Pig | BanKind::Install => {
                let mut next = state.banned_players.clone();
                let before = next.entries.len();
                next.entries
                    .retain(|entry| !(entry.kind == kind && entry.value == normalized));
                if next.entries.len() == before {
                    return Ok(false);
                }
                next.updated_at = Some(iso8601_now());
                atomic_write_json(&self.paths.banned_players, &next)?;
                state.banned_players = next;
                state.hashes.banned_players = hash_json(&state.banned_players)?;
            }
        }
        Ok(true)
    }

    pub fn list_bans(&self, filter: Option<BanKind>) -> Vec<BanView> {
        let now = now_ms();
        let state = self.state.read().expect("moderation lock");
        let include_players = filter.is_none()
            || matches!(
                filter,
                Some(BanKind::Player | BanKind::Pig | BanKind::Install)
            );
        let include_machines = filter.is_none() || filter == Some(BanKind::Machine);
        let include_ips = filter.is_none() || filter == Some(BanKind::Ip);
        let mut entries = Vec::new();
        if include_players {
            entries.extend(
                state
                    .banned_players
                    .entries
                    .iter()
                    .filter(|entry| filter.is_none() || filter == Some(entry.kind))
                    .map(|entry| ban_view(entry, now)),
            );
        }
        if include_machines {
            entries.extend(
                state
                    .banned_machines
                    .entries
                    .iter()
                    .map(|entry| ban_view(entry, now)),
            );
        }
        if include_ips {
            entries.extend(
                state
                    .banned_ips
                    .entries
                    .iter()
                    .map(|entry| ip_ban_view(entry, now)),
            );
        }
        entries
    }

    pub fn whitelist_add(&self, entry: NewWhitelistEntry) -> Result<WhitelistChange, String> {
        let normalized = WhitelistEntry {
            player_key: entry.player_key,
            machine_code: entry.machine_code,
            pig_id: entry.pig_id,
            name: entry.name,
            note: entry.note,
            enabled: entry.enabled.unwrap_or(true),
            added_at: Some(iso8601_now()),
            added_by: entry.added_by,
        }
        .normalize()?;
        let mut state = self.state.write().expect("moderation lock");
        let mut next = state.whitelist.clone();
        let existing = next.entries.iter().position(|current| {
            (normalized.player_key.is_some() && current.player_key == normalized.player_key)
                || (normalized.player_key.is_none()
                    && normalized.machine_code.is_some()
                    && current.machine_code == normalized.machine_code)
                || (normalized.player_key.is_none()
                    && normalized.machine_code.is_none()
                    && normalized.pig_id.is_some()
                    && current.pig_id == normalized.pig_id)
        });
        let created = existing.is_none();
        let result = if let Some(index) = existing {
            let mut updated = normalized;
            updated.added_at = next.entries[index].added_at.clone();
            next.entries[index] = updated.clone();
            updated
        } else {
            next.entries.push(normalized.clone());
            normalized
        };
        if next.entries.len() > MAX_ENTRIES {
            return Err(format!("白名单最多 {MAX_ENTRIES} 条"));
        }
        next.updated_at = Some(iso8601_now());
        atomic_write_json(&self.paths.whitelist, &next)?;
        state.whitelist = next;
        state.hashes.whitelist = hash_json(&state.whitelist)?;
        Ok(WhitelistChange {
            created,
            entry: result,
        })
    }

    pub fn whitelist_remove(&self, query: WhitelistQuery) -> Result<usize, String> {
        let player_key = normalize_optional(query.player_key, normalize_player_key, "playerKey")?;
        let machine_code =
            normalize_optional(query.machine_code, normalize_machine_code, "machineCode")?;
        let pig_id = normalize_optional(query.pig_id, normalize_pig_id, "pigId")?;
        if player_key.is_none() && machine_code.is_none() && pig_id.is_none() {
            return Err("remove 至少需要一个 playerKey/machineCode/pigId".to_string());
        }
        let mut state = self.state.write().expect("moderation lock");
        let mut next = state.whitelist.clone();
        let before = next.entries.len();
        next.entries.retain(|entry| {
            let matches_all = player_key
                .as_ref()
                .map(|key| entry.player_key.as_deref() == Some(key.as_str()))
                .unwrap_or(true)
                && machine_code
                    .as_ref()
                    .map(|code| entry.machine_code.as_deref() == Some(code.as_str()))
                    .unwrap_or(true)
                && pig_id
                    .as_ref()
                    .map(|pig| entry.pig_id.as_deref() == Some(pig.as_str()))
                    .unwrap_or(true);
            !matches_all
        });
        let removed = before - next.entries.len();
        if removed == 0 {
            return Ok(0);
        }
        next.updated_at = Some(iso8601_now());
        atomic_write_json(&self.paths.whitelist, &next)?;
        state.whitelist = next;
        state.hashes.whitelist = hash_json(&state.whitelist)?;
        Ok(removed)
    }

    pub fn whitelist_list(&self) -> Vec<WhitelistEntry> {
        self.state
            .read()
            .expect("moderation lock")
            .whitelist
            .entries
            .clone()
    }

    /// 清理已过期封禁；返回被清除的条目。写盘失败时不改内存状态。
    pub fn sweep_expired(&self, now: u64) -> Result<Vec<BanView>, String> {
        let mut state = self.state.write().expect("moderation lock");
        let mut expired = Vec::new();

        let mut players = state.banned_players.clone();
        let before = players.entries.len();
        players.entries.retain(|entry| {
            if !expires_active(entry.expires_at.as_deref(), now) {
                expired.push(ban_view(entry, now));
                false
            } else {
                true
            }
        });
        let players_changed = players.entries.len() != before;

        let mut machines = state.banned_machines.clone();
        let before = machines.entries.len();
        machines.entries.retain(|entry| {
            if !expires_active(entry.expires_at.as_deref(), now) {
                expired.push(ban_view(entry, now));
                false
            } else {
                true
            }
        });
        let machines_changed = machines.entries.len() != before;

        let mut ips = state.banned_ips.clone();
        let before = ips.entries.len();
        ips.entries.retain(|entry| {
            if !expires_active(entry.expires_at.as_deref(), now) {
                expired.push(ip_ban_view(entry, now));
                false
            } else {
                true
            }
        });
        let ips_changed = ips.entries.len() != before;

        if expired.is_empty() {
            return Ok(expired);
        }
        let updated_at = Some(format_timestamp(now));
        if players_changed {
            players.updated_at = updated_at.clone();
            atomic_write_json(&self.paths.banned_players, &players)?;
        }
        if machines_changed {
            machines.updated_at = updated_at.clone();
            atomic_write_json(&self.paths.banned_machines, &machines)?;
        }
        if ips_changed {
            ips.updated_at = updated_at;
            atomic_write_json(&self.paths.banned_ips, &ips)?;
        }
        if players_changed {
            state.banned_players = players;
            state.hashes.banned_players = hash_json(&state.banned_players)?;
        }
        if machines_changed {
            state.banned_machines = machines;
            state.hashes.banned_machines = hash_json(&state.banned_machines)?;
        }
        if ips_changed {
            state.banned_ips = ips;
            state.hashes.banned_ips = hash_json(&state.banned_ips)?;
        }
        Ok(expired)
    }
}

/// 启动策略：enforce + 空白名单默认拒绝启动，避免把所有人锁在外面却不知道。
pub fn check_startup_policy(
    config: &ModerationConfig,
    counts: &ModerationCounts,
) -> Result<(), String> {
    if config.whitelist == WhitelistMode::Enforce
        && counts.whitelist == 0
        && !config.allow_empty_whitelist
    {
        return Err(
            "moderation.whitelist=enforce 但白名单为空；请先添加白名单，或显式设置 allow_empty_whitelist=true（会锁死所有人）"
                .to_string(),
        );
    }
    Ok(())
}

/// 创建数据目录（仅首次创建时设为 0750）；拒绝目录本身是符号链接。
pub fn ensure_data_dir(path: &Path) -> Result<(), String> {
    if let Ok(metadata) = fs::symlink_metadata(path) {
        if metadata.file_type().is_symlink() {
            return Err(format!("数据目录不能是符号链接：{}", path.display()));
        }
        if !metadata.is_dir() {
            return Err(format!("数据目录不是目录：{}", path.display()));
        }
        return Ok(());
    }
    fs::create_dir_all(path)
        .map_err(|error| format!("创建数据目录 {} 失败：{error}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o750));
    }
    Ok(())
}

fn read_state(paths: &ModerationPaths) -> Result<State, String> {
    let mut whitelist: WhitelistFile =
        read_json(&paths.whitelist, "whitelist.json")?.unwrap_or_default();
    whitelist = normalize_whitelist(whitelist)?;
    let mut banned_players: BanFile =
        read_json(&paths.banned_players, "banned-players.json")?.unwrap_or_default();
    banned_players = normalize_ban_file(
        banned_players,
        "banned-players.json",
        &[BanKind::Player, BanKind::Pig, BanKind::Install],
    )?;
    let mut banned_machines: BanFile =
        read_json(&paths.banned_machines, "banned-machines.json")?.unwrap_or_default();
    banned_machines =
        normalize_ban_file(banned_machines, "banned-machines.json", &[BanKind::Machine])?;
    let mut banned_ips: IpBanFile =
        read_json(&paths.banned_ips, "banned-ips.json")?.unwrap_or_default();
    banned_ips = normalize_ip_file(banned_ips)?;
    Ok(State {
        hashes: FileHashes {
            whitelist: hash_json(&whitelist)?,
            banned_players: hash_json(&banned_players)?,
            banned_machines: hash_json(&banned_machines)?,
            banned_ips: hash_json(&banned_ips)?,
        },
        whitelist,
        banned_players,
        banned_machines,
        banned_ips,
    })
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path, label: &str) -> Result<Option<T>, String> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("读取 {label} 失败：{error}")),
    };
    if metadata.file_type().is_symlink() {
        return Err(format!("{label} 不能是符号链接：{}", path.display()));
    }
    if !metadata.is_file() {
        return Err(format!("{label} 不是普通文件：{}", path.display()));
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err(format!(
            "{label} 超过 {} MiB 上限",
            MAX_FILE_BYTES / 1024 / 1024
        ));
    }
    let text = fs::read_to_string(path).map_err(|error| format!("读取 {label} 失败：{error}"))?;
    let value = serde_json::from_str(&text)
        .map_err(|error| format!("{label} 解析失败（失败关闭）：{error}"))?;
    Ok(Some(value))
}

fn normalize_whitelist(mut file: WhitelistFile) -> Result<WhitelistFile, String> {
    if file.version != SCHEMA_VERSION {
        return Err(format!(
            "whitelist.json version={} 不受支持（需要 {}）",
            file.version, SCHEMA_VERSION
        ));
    }
    if file.entries.len() > MAX_ENTRIES {
        return Err(format!("whitelist.json 超过 {MAX_ENTRIES} 条"));
    }
    let mut entries = Vec::with_capacity(file.entries.len());
    for (index, entry) in file.entries.into_iter().enumerate() {
        entries.push(
            entry
                .normalize()
                .map_err(|error| format!("whitelist.json 第 {} 条：{error}", index + 1))?,
        );
    }
    file.entries = entries;
    if let Some(updated_at) = &file.updated_at {
        if parse_iso8601_ms(updated_at).is_none() {
            return Err("whitelist.json updatedAt 不是合法 UTC 时间".to_string());
        }
    }
    Ok(file)
}

fn normalize_ban_file(
    mut file: BanFile,
    label: &str,
    allowed: &[BanKind],
) -> Result<BanFile, String> {
    if file.version != SCHEMA_VERSION {
        return Err(format!(
            "{label} version={} 不受支持（需要 {}）",
            file.version, SCHEMA_VERSION
        ));
    }
    if file.entries.len() > MAX_ENTRIES {
        return Err(format!("{label} 超过 {MAX_ENTRIES} 条"));
    }
    let mut entries = Vec::with_capacity(file.entries.len());
    for (index, mut entry) in file.entries.into_iter().enumerate() {
        if !allowed.contains(&entry.kind) {
            return Err(format!(
                "{label} 第 {} 条 type={} 不属于该文件",
                index + 1,
                entry.kind
            ));
        }
        entry.value = normalize_ban_value(entry.kind, &entry.value)
            .map_err(|error| format!("{label} 第 {} 条：{error}", index + 1))?;
        entry.reason = validate_reason(&entry.reason)
            .map_err(|error| format!("{label} 第 {} 条：{error}", index + 1))?;
        if parse_iso8601_ms(&entry.created_at).is_none() {
            return Err(format!(
                "{label} 第 {} 条 createdAt 不是合法 UTC 时间",
                index + 1
            ));
        }
        if let Some(expires_at) = &entry.expires_at {
            if parse_iso8601_ms(expires_at).is_none() {
                return Err(format!(
                    "{label} 第 {} 条 expiresAt 不是合法 UTC 时间",
                    index + 1
                ));
            }
        }
        entry.note = sanitize_display(&entry.note, MAX_NOTE);
        entries.push(entry);
    }
    file.entries = entries;
    if let Some(updated_at) = &file.updated_at {
        if parse_iso8601_ms(updated_at).is_none() {
            return Err(format!("{label} updatedAt 不是合法 UTC 时间"));
        }
    }
    Ok(file)
}

fn normalize_ip_file(mut file: IpBanFile) -> Result<IpBanFile, String> {
    if file.version != SCHEMA_VERSION {
        return Err(format!(
            "banned-ips.json version={} 不受支持（需要 {}）",
            file.version, SCHEMA_VERSION
        ));
    }
    if file.entries.len() > MAX_ENTRIES {
        return Err(format!("banned-ips.json 超过 {MAX_ENTRIES} 条"));
    }
    let mut entries = Vec::with_capacity(file.entries.len());
    for (index, mut entry) in file.entries.into_iter().enumerate() {
        let cidr = Ipv4Cidr::parse(&entry.cidr)
            .map_err(|error| format!("banned-ips.json 第 {} 条：{error}", index + 1))?;
        if cidr.prefix() == 0 {
            return Err(format!("banned-ips.json 第 {} 条禁止 0.0.0.0/0", index + 1));
        }
        entry.cidr = cidr.canonical();
        entry.reason = validate_reason(&entry.reason)
            .map_err(|error| format!("banned-ips.json 第 {} 条：{error}", index + 1))?;
        if parse_iso8601_ms(&entry.created_at).is_none() {
            return Err(format!(
                "banned-ips.json 第 {} 条 createdAt 不是合法 UTC 时间",
                index + 1
            ));
        }
        if let Some(expires_at) = &entry.expires_at {
            if parse_iso8601_ms(expires_at).is_none() {
                return Err(format!(
                    "banned-ips.json 第 {} 条 expiresAt 不是合法 UTC 时间",
                    index + 1
                ));
            }
        }
        entry.note = sanitize_display(&entry.note, MAX_NOTE);
        entries.push(entry);
    }
    file.entries = entries;
    if let Some(updated_at) = &file.updated_at {
        if parse_iso8601_ms(updated_at).is_none() {
            return Err("banned-ips.json updatedAt 不是合法 UTC 时间".to_string());
        }
    }
    Ok(file)
}

fn counts_locked(state: &State) -> ModerationCounts {
    ModerationCounts {
        whitelist: state.whitelist.entries.len(),
        banned_players: state.banned_players.entries.len(),
        banned_machines: state.banned_machines.entries.len(),
        banned_ips: state.banned_ips.entries.len(),
    }
}

fn ban_view(entry: &BanEntry, now: u64) -> BanView {
    BanView {
        kind: entry.kind,
        value: entry.value.clone(),
        reason: entry.reason.clone(),
        created_at: entry.created_at.clone(),
        expires_at: entry.expires_at.clone(),
        created_by: entry.created_by.clone(),
        note: entry.note.clone(),
        active: expires_active(entry.expires_at.as_deref(), now),
    }
}

fn ip_ban_view(entry: &IpBanEntry, now: u64) -> BanView {
    BanView {
        kind: BanKind::Ip,
        value: entry.cidr.clone(),
        reason: entry.reason.clone(),
        created_at: entry.created_at.clone(),
        expires_at: entry.expires_at.clone(),
        created_by: entry.created_by.clone(),
        note: entry.note.clone(),
        active: expires_active(entry.expires_at.as_deref(), now),
    }
}

fn upsert_ban(file: &mut BanFile, entry: BanEntry) {
    if let Some(existing) = file
        .entries
        .iter_mut()
        .find(|current| current.kind == entry.kind && current.value == entry.value)
    {
        *existing = entry;
    } else {
        file.entries.push(entry);
    }
}

fn upsert_ip_ban(file: &mut IpBanFile, entry: IpBanEntry) {
    let target = Ipv4Cidr::parse(&entry.cidr)
        .map(|cidr| cidr.canonical())
        .unwrap_or_else(|_| entry.cidr.clone());
    if let Some(existing) = file.entries.iter_mut().find(|current| {
        Ipv4Cidr::parse(&current.cidr)
            .map(|cidr| cidr.canonical() == target)
            .unwrap_or(false)
    }) {
        *existing = entry;
    } else {
        file.entries.push(entry);
    }
}

fn validate_reason(raw: &str) -> Result<String, String> {
    let reason = sanitize_display(raw, MAX_REASON);
    if reason.is_empty() {
        return Err("必须提供 reason（最多 200 字符）".to_string());
    }
    Ok(reason)
}

fn validate_expires(raw: Option<&str>, now: u64) -> Result<Option<String>, String> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let parsed = parse_iso8601_ms(raw).ok_or_else(|| {
        format!("expiresAt 不是合法 UTC 时间：{raw}（形如 2027-01-01T00:00:00Z）")
    })?;
    if parsed <= now {
        return Err("expiresAt 必须晚于当前时间".to_string());
    }
    Ok(Some(format_timestamp(parsed)))
}

fn normalize_optional<F>(
    value: Option<String>,
    normalize: F,
    label: &str,
) -> Result<Option<String>, String>
where
    F: Fn(&str) -> Result<String, String>,
{
    match value {
        Some(value) if !value.trim().is_empty() => normalize(&value)
            .map(Some)
            .map_err(|error| format!("{label}: {error}")),
        Some(_) => Ok(None),
        None => Ok(None),
    }
}

fn normalize_ban_value(kind: BanKind, raw: &str) -> Result<String, String> {
    match kind {
        BanKind::Ip => Ok(Ipv4Cidr::parse(raw)?.canonical()),
        BanKind::Machine => normalize_machine_code(raw),
        BanKind::Player => normalize_player_key(raw),
        BanKind::Pig => normalize_pig_id(raw),
        BanKind::Install => normalize_install_id(raw),
    }
}

pub fn normalize_machine_code(raw: &str) -> Result<String, String> {
    let value = raw.trim().to_ascii_uppercase();
    if value.is_empty() || value.chars().count() > 64 {
        return Err("machineCode 长度必须在 1–64".to_string());
    }
    if !value
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || character == '-' || character == '_')
    {
        return Err("machineCode 只允许 A-Z 0-9 - _".to_string());
    }
    Ok(value)
}

pub fn normalize_player_key(raw: &str) -> Result<String, String> {
    let value = raw.trim().to_string();
    if value.is_empty() || value.chars().count() > 200 {
        return Err("playerKey 长度必须在 1–200".to_string());
    }
    if !value.chars().all(|character| {
        character.is_ascii_alphanumeric()
            || matches!(character, '+' | '/' | '=' | ':' | '_' | '-' | '.')
    }) {
        return Err("playerKey 含非法字符".to_string());
    }
    Ok(value)
}

pub fn normalize_pig_id(raw: &str) -> Result<String, String> {
    normalize_lower_id(raw, "pigId")
}

pub fn normalize_install_id(raw: &str) -> Result<String, String> {
    normalize_lower_id(raw, "installId")
}

fn normalize_lower_id(raw: &str, label: &str) -> Result<String, String> {
    let value = raw.trim().to_ascii_lowercase();
    if value.is_empty() || value.chars().count() > 128 {
        return Err(format!("{label} 长度必须在 1–128"));
    }
    if !value
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.'))
    {
        return Err(format!("{label} 含非法字符"));
    }
    Ok(value)
}

fn sanitize_display(raw: &str, max: usize) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|character| !character.is_control())
        .collect();
    cleaned.trim().chars().take(max).collect()
}

fn hash_json<T: Serialize>(value: &T) -> Result<[u8; 32], String> {
    let bytes = serde_json::to_vec(value).map_err(|error| format!("序列化名单失败：{error}"))?;
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    Ok(hasher.finalize().into())
}

fn atomic_write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("路径没有父目录：{}", path.display()))?;
    ensure_no_symlink(parent)?;
    ensure_no_symlink(path)?;
    let bytes =
        serde_json::to_vec_pretty(value).map_err(|error| format!("序列化名单失败：{error}"))?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("list.json");
    let temp = parent.join(format!(
        ".{file_name}.tmp-{}-{}",
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let result = (|| -> Result<(), String> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|error| format!("创建临时名单 {} 失败：{error}", temp.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(|error| format!("设置临时名单权限失败：{error}"))?;
        }
        file.write_all(&bytes)
            .and_then(|_| file.write_all(b"\n"))
            .and_then(|_| file.sync_all())
            .map_err(|error| format!("写入临时名单 {} 失败：{error}", temp.display()))?;
        fs::rename(&temp, path)
            .map_err(|error| format!("替换名单 {} 失败：{error}", path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))
                .map_err(|error| format!("设置名单权限失败：{error}"))?;
        }
        let directory = File::open(parent)
            .map_err(|error| format!("打开目录 {} 失败：{error}", parent.display()))?;
        directory
            .sync_all()
            .map_err(|error| format!("fsync 目录 {} 失败：{error}", parent.display()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn ensure_no_symlink(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            Err(format!("拒绝符号链接：{}", path.display()))
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("检查路径 {} 失败：{error}", path.display())),
    }
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{IdentityMode, WhitelistMatch, WhitelistMode};
    use serde_json::Value;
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

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }

        fn write(&self, name: &str, text: &str) {
            std::fs::write(self.path(name), text).expect("write fixture");
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn load_store(temp: &TempDir) -> ModerationStore {
        ModerationStore::load(ModerationPaths::new(&temp.0)).expect("load store")
    }

    fn identity(machine: Option<&str>, player: Option<&str>, pig: Option<&str>) -> JoinIdentity {
        JoinIdentity {
            player_key: player.map(ToString::to_string),
            machine_code: machine.map(ToString::to_string),
            pig_id: pig.map(ToString::to_string),
            install_id: None,
        }
    }

    #[test]
    fn cidr_normalizes_and_matches() {
        let cidr = Ipv4Cidr::parse("203.0.113.77/24").expect("cidr");
        assert_eq!(cidr.canonical(), "203.0.113.0/24");
        assert!(cidr.contains("203.0.113.7".parse().unwrap()));
        assert!(!cidr.contains("203.0.114.7".parse().unwrap()));
        assert_eq!(
            Ipv4Cidr::parse("198.51.100.7").unwrap().canonical(),
            "198.51.100.7/32"
        );
        assert!(Ipv4Cidr::parse("0.0.0.0/0")
            .unwrap()
            .contains("8.8.8.8".parse().unwrap()));
        assert!(Ipv4Cidr::parse("::1/128").is_err());
        assert!(Ipv4Cidr::parse("203.0.113.7/33").is_err());
    }

    #[test]
    fn iso8601_roundtrip() {
        assert_eq!(parse_iso8601_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_iso8601_ms("2026-12-02T12:00:00.123Z"),
            Some(1_796_212_800_123)
        );
        assert_eq!(
            parse_iso8601_ms("2026-12-02T12:00:00+00:00"),
            Some(1_796_212_800_000)
        );
        assert!(parse_iso8601_ms("2026-13-02T12:00:00Z").is_none());
        assert!(parse_iso8601_ms("not-a-time").is_none());
    }

    #[test]
    fn missing_files_are_empty_and_counts_match() {
        let temp = TempDir::new("empty");
        let store = load_store(&temp);
        assert_eq!(store.counts(), ModerationCounts::default());
        assert!(store
            .check_join(
                WhitelistMode::Off,
                WhitelistMatch::Machine,
                None,
                &JoinIdentity::default()
            )
            .is_allowed());
    }

    #[test]
    fn wrong_version_fails_closed() {
        let temp = TempDir::new("version");
        temp.write("whitelist.json", r#"{"version":2,"entries":[]}"#);
        let error = ModerationStore::load(ModerationPaths::new(&temp.0)).unwrap_err();
        assert!(error.contains("version=2"), "{error}");
    }

    #[test]
    fn unknown_field_fails_closed() {
        let temp = TempDir::new("unknown");
        temp.write(
            "banned-ips.json",
            r#"{"version":1,"entries":[{"cidr":"203.0.113.7","reason":"x","createdAt":"2026-12-02T12:00:00Z","expiresAt":null,"createdBy":"uid:0","note":"","extra":1}]}"#,
        );
        let error = ModerationStore::load(ModerationPaths::new(&temp.0)).unwrap_err();
        assert!(error.contains("unknown field"), "{error}");
    }

    #[test]
    fn whitelist_schema_and_matching_modes() {
        let temp = TempDir::new("whitelist");
        temp.write(
            "whitelist.json",
            r#"{"version":1,"updatedAt":"2026-12-02T12:00:00Z","entries":[
                {"machineCode":"mc-7f3a-9c21","name":"小明","enabled":true,"addedAt":"2026-12-02T12:00:00Z","addedBy":"uid:0"},
                {"playerKey":"ed25519:AbCdEf","enabled":true}
            ]}"#,
        );
        let store = load_store(&temp);
        assert!(store
            .check_join(
                WhitelistMode::Enforce,
                WhitelistMatch::Machine,
                None,
                &identity(Some("MC-7F3A-9C21"), None, None)
            )
            .is_allowed());
        assert!(store
            .check_join(
                WhitelistMode::Enforce,
                WhitelistMatch::Player,
                None,
                &identity(Some("MC-7F3A-9C21"), None, None)
            )
            .reason()
            .is_some_and(|reason| reason == "identity-required"));
        assert!(store
            .check_join(
                WhitelistMode::Enforce,
                WhitelistMatch::Player,
                None,
                &identity(None, Some("ed25519:AbCdEf"), None)
            )
            .is_allowed());
        assert!(store
            .check_join(
                WhitelistMode::Enforce,
                WhitelistMatch::Machine,
                None,
                &identity(Some("MC-OTHER"), None, None)
            )
            .reason()
            .is_some_and(|reason| reason == "not-whitelisted"));
    }

    #[test]
    fn bans_beat_whitelist_and_expire() {
        let temp = TempDir::new("bans");
        temp.write(
            "whitelist.json",
            r#"{"version":1,"entries":[{"machineCode":"MC-AAAA","enabled":true}]}"#,
        );
        let store = load_store(&temp);
        store
            .add_ban(NewBan {
                kind: BanKind::Machine,
                value: "mc-aaaa".to_string(),
                reason: "grief".to_string(),
                expires_at: None,
                created_by: Some("uid:0".to_string()),
                note: None,
            })
            .expect("ban");
        let decision = store.check_join(
            WhitelistMode::Enforce,
            WhitelistMatch::Machine,
            None,
            &identity(Some("MC-AAAA"), None, None),
        );
        assert_eq!(
            decision,
            JoinDecision::Reject(JoinRejectReason::BannedMachine)
        );

        let temp2 = TempDir::new("expired");
        let store2 = load_store(&temp2);
        let expires = format_timestamp(now_ms() + 60_000);
        store2
            .add_ban(NewBan {
                kind: BanKind::Ip,
                value: "203.0.113.0/24".to_string(),
                reason: "scan".to_string(),
                expires_at: Some(expires),
                created_by: None,
                note: None,
            })
            .expect("ban");
        assert_eq!(
            store2.check_join(
                WhitelistMode::Off,
                WhitelistMatch::Machine,
                Some("203.0.113.7".parse().unwrap()),
                &JoinIdentity::default()
            ),
            JoinDecision::Reject(JoinRejectReason::BannedIp)
        );
        let expired = store2.sweep_expired(now_ms() + 120_000).expect("sweep");
        assert_eq!(expired.len(), 1);
        assert!(store2.list_bans(None).is_empty());
        assert!(store2
            .check_join(
                WhitelistMode::Off,
                WhitelistMatch::Machine,
                Some("203.0.113.7".parse().unwrap()),
                &JoinIdentity::default()
            )
            .is_allowed());
    }

    #[test]
    fn ban_requires_reason_and_rejects_root_cidr() {
        let temp = TempDir::new("ban-errors");
        let store = load_store(&temp);
        assert!(store
            .add_ban(NewBan {
                kind: BanKind::Ip,
                value: "203.0.113.7".to_string(),
                reason: "  ".to_string(),
                expires_at: None,
                created_by: None,
                note: None,
            })
            .is_err());
        assert!(store
            .add_ban(NewBan {
                kind: BanKind::Ip,
                value: "0.0.0.0/0".to_string(),
                reason: "all".to_string(),
                expires_at: None,
                created_by: None,
                note: None,
            })
            .is_err());
        assert!(store
            .add_ban(NewBan {
                kind: BanKind::Ip,
                value: "203.0.113.7".to_string(),
                reason: "past".to_string(),
                expires_at: Some("2000-01-01T00:00:00Z".to_string()),
                created_by: None,
                note: None,
            })
            .is_err());
    }

    #[test]
    fn atomic_write_replaces_file_and_sets_mode() {
        let temp = TempDir::new("atomic");
        let store = load_store(&temp);
        store
            .add_ban(NewBan {
                kind: BanKind::Machine,
                value: "mc-1111".to_string(),
                reason: "test".to_string(),
                expires_at: None,
                created_by: None,
                note: None,
            })
            .expect("add");
        let text = std::fs::read_to_string(temp.path("banned-machines.json")).expect("read");
        let parsed: Value = serde_json::from_str(&text).expect("parse");
        assert_eq!(parsed["version"], 1);
        assert_eq!(parsed["entries"][0]["value"], "MC-1111");
        assert!(!text.contains("tmp-"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(temp.path("banned-machines.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        let leftovers: Vec<_> = std::fs::read_dir(&temp.0)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn reload_failure_keeps_previous_state() {
        let temp = TempDir::new("reload");
        let store = load_store(&temp);
        store
            .whitelist_add(NewWhitelistEntry {
                machine_code: Some("MC-GOOD".to_string()),
                ..Default::default()
            })
            .expect("add");
        assert_eq!(store.counts().whitelist, 1);
        temp.write("whitelist.json", "{ broken json");
        assert!(store.reload().is_err());
        assert_eq!(store.counts().whitelist, 1);
        temp.write("whitelist.json", r#"{"version":1,"entries":[]}"#);
        let outcome = store.reload().expect("reload");
        assert!(outcome.changed.contains(&"whitelist".to_string()));
        assert_eq!(store.counts().whitelist, 0);
    }

    #[test]
    fn whitelist_add_update_remove() {
        let temp = TempDir::new("whitelist-admin");
        let store = load_store(&temp);
        let change = store
            .whitelist_add(NewWhitelistEntry {
                machine_code: Some("mc-abcd".to_string()),
                name: Some("小明".to_string()),
                note: Some("朋友".to_string()),
                added_by: Some("uid:0".to_string()),
                ..Default::default()
            })
            .expect("add");
        assert!(change.created);
        assert_eq!(store.counts().whitelist, 1);
        let change = store
            .whitelist_add(NewWhitelistEntry {
                machine_code: Some("MC-ABCD".to_string()),
                note: Some("更新".to_string()),
                ..Default::default()
            })
            .expect("update");
        assert!(!change.created);
        assert_eq!(store.counts().whitelist, 1);
        let removed = store
            .whitelist_remove(WhitelistQuery {
                machine_code: Some("mc-abcd".to_string()),
                ..Default::default()
            })
            .expect("remove");
        assert_eq!(removed, 1);
        assert_eq!(store.counts().whitelist, 0);
    }

    #[test]
    fn symlink_list_is_rejected() {
        #[cfg(unix)]
        {
            let temp = TempDir::new("symlink");
            let target = temp.path("real.json");
            std::fs::write(&target, r#"{"version":1,"entries":[]}"#).unwrap();
            std::os::unix::fs::symlink(&target, temp.path("whitelist.json")).unwrap();
            let error = ModerationStore::load(ModerationPaths::new(&temp.0)).unwrap_err();
            assert!(error.contains("符号链接"), "{error}");
        }
    }

    #[test]
    fn startup_policy_blocks_empty_enforce() {
        let config = ModerationConfig {
            whitelist: WhitelistMode::Enforce,
            ..Default::default()
        };
        assert!(check_startup_policy(&config, &ModerationCounts::default()).is_err());
        let allow = ModerationConfig {
            allow_empty_whitelist: true,
            ..config
        };
        assert!(check_startup_policy(&allow, &ModerationCounts::default()).is_ok());
        let _ = IdentityMode::Soft;
    }
}
