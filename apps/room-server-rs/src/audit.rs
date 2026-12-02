//! JSONL 审计：固定事件名、字段脱敏、按大小轮转、按天保留。
//!
//! 审计写入使用 O_APPEND；管理操作用 `write_durable`（fsync），普通 join 可用
//! `write`（缓冲）。写失败由调用方决定：管理操作应拒绝执行，join 只告警。

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

use crate::util::iso8601_now;

pub mod events {
    pub const SERVER_START: &str = "server_start";
    pub const SERVER_STOP: &str = "server_stop";
    pub const JOIN: &str = "join";
    pub const LEAVE: &str = "leave";
    pub const KICK: &str = "kick";
    pub const BAN: &str = "ban";
    pub const UNBAN: &str = "unban";
    pub const WHITELIST: &str = "whitelist";
    pub const RELOAD: &str = "reload";
    pub const AUTH_FAIL: &str = "auth_fail";
    pub const RATE_LIMIT: &str = "rate_limit";
    pub const PROXY_HEADER_INVALID: &str = "proxy_header_invalid";
    pub const CONFIG_ERROR: &str = "config_error";
    pub const BAN_EXPIRED: &str = "ban_expired";
}

const MAX_ROTATED: u32 = 9;
const MAX_FIELD_CHARS: usize = 512;
const MAX_FIELD_NAME: usize = 64;

struct Inner {
    file: File,
    written: u64,
    last_cleanup_ms: u64,
}

pub struct AuditLog {
    path: PathBuf,
    max_bytes: u64,
    retention_days: u32,
    inner: Mutex<Inner>,
}

impl AuditLog {
    pub fn open(
        path: impl AsRef<Path>,
        max_bytes: u64,
        retention_days: u32,
    ) -> Result<Self, String> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            if !parent.exists() {
                fs::create_dir_all(parent)
                    .map_err(|error| format!("创建审计目录 {} 失败：{error}", parent.display()))?;
            }
            if parent.is_symlink() {
                return Err(format!("审计目录不能是符号链接：{}", parent.display()));
            }
        }
        ensure_no_symlink(&path)?;
        let file = open_append(&path)?;
        set_mode_0600(&path)?;
        let written = file
            .metadata()
            .map_err(|error| format!("读取审计文件信息失败：{error}"))?
            .len();
        let log = Self {
            path,
            max_bytes: max_bytes.max(4_096),
            retention_days,
            inner: Mutex::new(Inner {
                file,
                written,
                last_cleanup_ms: 0,
            }),
        };
        log.rotate_if_needed(0)?;
        let _ = log.cleanup_retention(now_ms());
        Ok(log)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 缓冲写；用于 join/leave 等高频事件。
    pub fn write(&self, event: &str, result: &str, fields: Value) -> Result<(), String> {
        self.write_inner(event, result, fields, false)
    }

    /// 管理操作：写后 fsync；失败时调用方应拒绝执行。
    pub fn write_durable(&self, event: &str, result: &str, fields: Value) -> Result<(), String> {
        self.write_inner(event, result, fields, true)
    }

    /// 进房审计；M4 网络层在 join 成功/拒绝后调用。字段只放 playerId/
    /// clientIp/peerIp/machineCode/pigId/playerKey 等，不要放完整 profile。
    pub fn record_join(&self, result: &str, fields: Value) -> Result<(), String> {
        self.write_inner(events::JOIN, result, fields, false)
    }

    /// 离房审计；M4 网络层调用。
    pub fn record_leave(&self, result: &str, fields: Value) -> Result<(), String> {
        self.write_inner(events::LEAVE, result, fields, false)
    }

    /// 认证失败审计；M3/M4 调用（不要记录 token/Authorization）。
    pub fn record_auth_fail(&self, fields: Value) -> Result<(), String> {
        self.write_inner(events::AUTH_FAIL, "fail", fields, false)
    }

    /// 限流审计；M3 调用（同一 IP 高频错误应采样，避免日志洪水）。
    pub fn record_rate_limit(&self, fields: Value) -> Result<(), String> {
        self.write_inner(events::RATE_LIMIT, "fail", fields, false)
    }

    pub fn check_writable(&self) -> Result<(), String> {
        let _file = open_append(&self.path)?;
        Ok(())
    }

    fn write_inner(
        &self,
        event: &str,
        result: &str,
        fields: Value,
        durable: bool,
    ) -> Result<(), String> {
        self.maybe_cleanup(now_ms());
        let mut object = Map::new();
        object.insert("ts".to_string(), Value::String(iso8601_now()));
        object.insert("event".to_string(), Value::String(event.to_string()));
        object.insert("result".to_string(), Value::String(result.to_string()));
        if let Value::Object(fields) = sanitize(fields) {
            for (key, value) in fields {
                if key != "ts" && key != "event" && key != "result" {
                    object.insert(key, value);
                }
            }
        }
        let line = serde_json::to_vec(&Value::Object(object))
            .map_err(|error| format!("审计序列化失败：{error}"))?;

        let mut inner = self.inner.lock().map_err(|_| "审计锁已损坏".to_string())?;
        if inner.written > 0 && inner.written + line.len() as u64 + 1 > self.max_bytes {
            self.rotate_locked(&mut inner)?;
        }
        inner
            .file
            .write_all(&line)
            .and_then(|_| inner.file.write_all(b"\n"))
            .map_err(|error| format!("写审计失败：{error}"))?;
        inner.written += line.len() as u64 + 1;
        if durable {
            inner
                .file
                .sync_all()
                .map_err(|error| format!("fsync 审计失败：{error}"))?;
        }
        Ok(())
    }

    fn rotate_if_needed(&self, incoming: usize) -> Result<(), String> {
        let mut inner = self.inner.lock().map_err(|_| "审计锁已损坏".to_string())?;
        if inner.written > 0 && inner.written + incoming as u64 > self.max_bytes {
            self.rotate_locked(&mut inner)?;
        }
        Ok(())
    }

    fn rotate_locked(&self, inner: &mut Inner) -> Result<(), String> {
        inner
            .file
            .sync_all()
            .map_err(|error| format!("轮转前 fsync 审计失败：{error}"))?;
        let rotated = |index: u32| -> PathBuf { rotated_path(&self.path, index) };
        if rotated(MAX_ROTATED).exists() {
            fs::remove_file(rotated(MAX_ROTATED)).map_err(|error| {
                format!(
                    "删除旧审计 {} 失败：{error}",
                    rotated(MAX_ROTATED).display()
                )
            })?;
        }
        for index in (1..MAX_ROTATED).rev() {
            if rotated(index).exists() {
                fs::rename(rotated(index), rotated(index + 1)).map_err(|error| {
                    format!(
                        "轮转审计 {} -> {} 失败：{error}",
                        rotated(index).display(),
                        rotated(index + 1).display()
                    )
                })?;
            }
        }
        if self.path.exists() {
            fs::rename(&self.path, rotated(1))
                .map_err(|error| format!("轮转审计 {} 失败：{error}", self.path.display()))?;
        }
        let file = open_append(&self.path)?;
        set_mode_0600(&self.path)?;
        inner.file = file;
        inner.written = 0;
        Ok(())
    }

    /// 删除超过保留期的 `.1..N` 文件；返回删除数量。
    pub fn cleanup_retention(&self, now_ms: u64) -> Result<usize, String> {
        let parent = self.path.parent().unwrap_or_else(|| Path::new("."));
        let base = self
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| "审计文件名不是 UTF-8".to_string())?;
        let cutoff = now_ms.saturating_sub(u64::from(self.retention_days) * 86_400_000);
        let mut removed = 0;
        let entries = match fs::read_dir(parent) {
            Ok(entries) => entries,
            Err(_) => return Ok(0),
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let Some(suffix) = name.strip_prefix(&format!("{base}.")) else {
                continue;
            };
            let Ok(index) = suffix.parse::<u32>() else {
                continue;
            };
            if index == 0 || index > MAX_ROTATED {
                continue;
            }
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            let modified = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|duration| duration.as_millis() as u64)
                .unwrap_or(0);
            if modified < cutoff {
                if fs::remove_file(entry.path()).is_ok() {
                    removed += 1;
                }
            }
        }
        Ok(removed)
    }

    /// 每天最多扫描一次保留期，避免每次写都 readdir。
    pub fn maybe_cleanup(&self, now_ms: u64) {
        let should = self
            .inner
            .lock()
            .map(|mut inner| {
                if now_ms.saturating_sub(inner.last_cleanup_ms) >= 86_400_000 {
                    inner.last_cleanup_ms = now_ms;
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
        if should {
            let _ = self.cleanup_retention(now_ms);
        }
    }
}

pub fn actor(uid: u32, gid: u32, pid: Option<u32>) -> Value {
    json!({ "uid": uid, "gid": gid, "pid": pid })
}

pub fn target(kind: &str, value: &str) -> Value {
    json!({ "type": kind, "value": value })
}

fn rotated_path(path: &Path, index: u32) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".{index}"));
    PathBuf::from(name)
}

fn open_append(path: &Path) -> Result<File, String> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .open(path)
        .map_err(|error| format!("打开审计文件 {} 失败：{error}", path.display()))
}

fn set_mode_0600(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|error| format!("设置审计权限失败：{error}"))?;
    }
    Ok(())
}

fn ensure_no_symlink(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            Err(format!("审计文件不能是符号链接：{}", path.display()))
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("检查审计路径失败：{error}")),
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn forbidden_field(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    matches!(lower.as_str(), "auth" | "body" | "profile")
        || lower.contains("token")
        || lower.contains("secret")
        || lower.contains("password")
        || lower.contains("passwd")
        || lower.contains("authorization")
        || lower.contains("cookie")
        || lower.contains("credential")
}

fn sanitize(value: Value) -> Value {
    sanitize_depth(value, 0)
}

fn sanitize_depth(value: Value, depth: usize) -> Value {
    if depth > 3 {
        return Value::Null;
    }
    match value {
        Value::String(text) => {
            Value::String(text.chars().take(MAX_FIELD_CHARS).collect::<String>())
        }
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .take(32)
                .map(|item| sanitize_depth(item, depth + 1))
                .collect(),
        ),
        Value::Object(map) => {
            let mut clean = Map::new();
            for (key, item) in map {
                if key.len() > MAX_FIELD_NAME || forbidden_field(&key) {
                    continue;
                }
                clean.insert(key, sanitize_depth(item, depth + 1));
            }
            Value::Object(clean)
        }
        other => other,
    }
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

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn read_lines(path: &Path) -> Vec<Value> {
        std::fs::read_to_string(path)
            .expect("read audit")
            .lines()
            .map(|line| serde_json::from_str(line).expect("json line"))
            .collect()
    }

    #[test]
    fn writes_fixed_fields_and_redacts() {
        let temp = TempDir::new("audit-redact");
        let log = AuditLog::open(temp.path("audit.log"), 1_000_000, 30).expect("open");
        log.write_durable(
            events::JOIN,
            "ok",
            json!({
                "token": "super-secret-token",
                "secret": "nope",
                "password": "nope",
                "authorization": "Bearer nope",
                "profile": {"name": "full"},
                "body": {"x": 1},
                "playerId": "p1",
                "machineCode": "MC-1234",
                "note": "line1\nline2",
            }),
        )
        .expect("write");
        let lines = read_lines(&log.path());
        assert_eq!(lines.len(), 1);
        let line = &lines[0];
        assert_eq!(line["event"], "join");
        assert_eq!(line["result"], "ok");
        assert_eq!(line["playerId"], "p1");
        assert_eq!(line["machineCode"], "MC-1234");
        assert_eq!(line["note"], "line1\nline2");
        for key in [
            "token",
            "secret",
            "password",
            "authorization",
            "profile",
            "body",
        ] {
            assert!(line.get(key).is_none(), "{key} must be dropped");
        }
        assert!(line["ts"].as_str().unwrap().ends_with('Z'));
    }

    #[test]
    fn control_chars_stay_on_one_physical_line() {
        let temp = TempDir::new("audit-control");
        let log = AuditLog::open(temp.path("audit.log"), 1_000_000, 30).expect("open");
        log.write(events::AUTH_FAIL, "fail", json!({"detail": "a\nb\tc"}))
            .expect("write");
        let text = std::fs::read_to_string(log.path()).expect("read");
        assert_eq!(text.lines().count(), 1);
        assert!(text.contains("\\n"));
    }

    #[test]
    fn rotates_by_size() {
        let temp = TempDir::new("audit-rotate");
        let log = AuditLog::open(temp.path("audit.log"), 4_096, 30).expect("open");
        for index in 0..40 {
            log.write(
                events::JOIN,
                "ok",
                json!({"playerId": format!("player-{index}"), "padding": "x".repeat(120)}),
            )
            .expect("write");
        }
        assert!(temp.path("audit.log.1").exists());
        assert!(std::fs::metadata(log.path()).unwrap().len() <= 4_096);
    }

    #[test]
    fn retention_removes_old_rotated_files() {
        let temp = TempDir::new("audit-retention");
        let log = AuditLog::open(temp.path("audit.log"), 1_000_000, 30).expect("open");
        std::fs::write(temp.path("audit.log.1"), "old\n").expect("write old");
        let removed = log.cleanup_retention(u64::MAX).expect("cleanup");
        assert_eq!(removed, 1);
        assert!(!temp.path("audit.log.1").exists());
    }

    #[test]
    fn file_mode_is_0600() {
        let temp = TempDir::new("audit-mode");
        let log = AuditLog::open(temp.path("audit.log"), 1_000_000, 30).expect("open");
        log.write(events::SERVER_START, "ok", json!({})).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(log.path()).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn join_leave_auth_helpers_use_fixed_event_names() {
        let temp = TempDir::new("audit-helpers");
        let log = AuditLog::open(temp.path("audit.log"), 1_000_000, 30).expect("open");
        log.record_join("ok", json!({"playerId": "p1"})).unwrap();
        log.record_leave("ok", json!({"playerId": "p1"})).unwrap();
        log.record_auth_fail(json!({"reason": "bad-token"}))
            .unwrap();
        log.record_rate_limit(json!({"clientIp": "203.0.113.7"}))
            .unwrap();
        let lines = read_lines(log.path());
        let names: Vec<&str> = lines
            .iter()
            .map(|line| line["event"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["join", "leave", "auth_fail", "rate_limit"]);
        assert_eq!(lines[2]["result"], "fail");
    }

    #[test]
    fn actor_and_target_shape() {
        assert_eq!(
            actor(0, 1000, Some(42)),
            json!({"uid": 0, "gid": 1000, "pid": 42})
        );
        assert_eq!(
            target("machine", "MC-1234"),
            json!({"type": "machine", "value": "MC-1234"})
        );
    }
}
