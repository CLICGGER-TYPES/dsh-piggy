//! 客户端 IP 还原、trusted proxy 校验、连接上限与限流。
//!
//! MVP 只处理 IPv4：监听器仍是 IPv4，XFF 里出现 IPv6 时按非法头处理
//! （IPv4-mapped IPv6 归一化为 IPv4）。所有限流 key 都使用 clientIp。

use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::http::HeaderMap;

use crate::config::LimitsConfig;
use crate::moderation::Ipv4Cidr;

pub const JOIN_WINDOW: Duration = Duration::from_secs(60);
pub const CAPABILITIES_WINDOW: Duration = Duration::from_secs(60);
pub const CAPABILITIES_PER_IP: u32 = 60;
const MAX_TRACKED_IPS: usize = 4_096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientInfo {
    pub peer_ip: IpAddr,
    pub client_ip: IpAddr,
    /// 是否采用了 X-Forwarded-For。
    pub forwarded: bool,
    /// trusted peer 发了 XFF，但头非法/多值；已回退到 peer。
    pub invalid_forwarded: bool,
}

impl ClientInfo {
    pub fn client_ipv4(&self) -> Ipv4Addr {
        ipv4_of(self.client_ip).unwrap_or(Ipv4Addr::UNSPECIFIED)
    }

    pub fn peer_ipv4(&self) -> Ipv4Addr {
        ipv4_of(self.peer_ip).unwrap_or(Ipv4Addr::UNSPECIFIED)
    }
}

pub fn ipv4_of(ip: IpAddr) -> Option<Ipv4Addr> {
    match ip {
        IpAddr::V4(address) => Some(address),
        IpAddr::V6(address) => address.to_ipv4_mapped(),
    }
}

fn parse_ipv4_literal(raw: &str) -> Option<Ipv4Addr> {
    match raw.trim().parse::<IpAddr>().ok()? {
        IpAddr::V4(address) => Some(address),
        IpAddr::V6(address) => address.to_ipv4_mapped(),
    }
}

pub fn trusted_contains(trusted: &[Ipv4Cidr], ip: IpAddr) -> bool {
    trusted.iter().any(|cidr| cidr.contains(ip))
}

/// 只信 trusted CIDR 对端发来的 XFF；从右往左跳过 trusted，取第一个非 trusted。
/// 多个 XFF 头、非法地址、IPv6 → 回退 peer 并标记 invalid。
pub fn resolve_client(peer: IpAddr, headers: &HeaderMap, trusted: &[Ipv4Cidr]) -> ClientInfo {
    let mut values = headers.get_all("x-forwarded-for").iter();
    let first = values.next();
    let multiple = values.next().is_some();
    let trusted_peer = trusted_contains(trusted, peer);
    if !trusted_peer || first.is_none() {
        return ClientInfo {
            peer_ip: peer,
            client_ip: peer,
            forwarded: false,
            invalid_forwarded: false,
        };
    }
    if multiple {
        return ClientInfo {
            peer_ip: peer,
            client_ip: peer,
            forwarded: false,
            invalid_forwarded: true,
        };
    }
    let Some(value) = first.and_then(|value| value.to_str().ok()) else {
        return ClientInfo {
            peer_ip: peer,
            client_ip: peer,
            forwarded: false,
            invalid_forwarded: true,
        };
    };
    let mut chain = Vec::new();
    for part in value.split(',') {
        let Some(address) = parse_ipv4_literal(part) else {
            return ClientInfo {
                peer_ip: peer,
                client_ip: peer,
                forwarded: false,
                invalid_forwarded: true,
            };
        };
        chain.push(address);
    }
    if chain.is_empty() {
        return ClientInfo {
            peer_ip: peer,
            client_ip: peer,
            forwarded: false,
            invalid_forwarded: true,
        };
    }
    let client = chain
        .iter()
        .rev()
        .find(|address| !trusted_contains(trusted, IpAddr::V4(**address)))
        .copied()
        .unwrap_or(chain[0]);
    ClientInfo {
        peer_ip: peer,
        client_ip: IpAddr::V4(client),
        forwarded: true,
        invalid_forwarded: false,
    }
}

/// 只有 trusted peer 的单个 X-Forwarded-Host 才被采信；多值视为非法。
pub fn forwarded_host(headers: &HeaderMap, trusted_peer: bool) -> Result<Option<String>, ()> {
    let mut values = headers.get_all("x-forwarded-host").iter();
    let first = values.next();
    if first.is_none() {
        return Ok(None);
    }
    if !trusted_peer {
        return Ok(None);
    }
    if values.next().is_some() {
        return Err(());
    }
    let text = first
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or(())?;
    Ok(Some(text.to_string()))
}

/// 房间 kick/ban 的 IP 目标：支持单 IP 和 IPv4 CIDR。
pub fn ip_filter_matches(filter: &str, ip: Option<IpAddr>) -> bool {
    let Some(ip) = ip else {
        return false;
    };
    let text = filter.trim();
    if text.contains('/') {
        return Ipv4Cidr::parse(text)
            .map(|cidr| cidr.contains(ip))
            .unwrap_or(false);
    }
    parse_ipv4_literal(text)
        .map(|address| ipv4_of(ip) == Some(address))
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// 连接上限
// ---------------------------------------------------------------------------

#[derive(Default)]
struct ConnectionState {
    total: usize,
    per_ip: HashMap<Ipv4Addr, usize>,
}

pub struct ConnectionLimiter {
    state: Mutex<ConnectionState>,
}

impl Default for ConnectionLimiter {
    fn default() -> Self {
        Self {
            state: Mutex::new(ConnectionState::default()),
        }
    }
}

impl ConnectionLimiter {
    pub fn try_acquire(
        self: &Arc<Self>,
        ip: IpAddr,
        max_total: usize,
        max_per_ip: usize,
    ) -> Option<ConnectionGuard> {
        let address = ipv4_of(ip).unwrap_or(Ipv4Addr::UNSPECIFIED);
        let mut state = self.state.lock().ok()?;
        if max_total == 0 || state.total >= max_total {
            return None;
        }
        let current = state.per_ip.get(&address).copied().unwrap_or(0);
        if max_per_ip == 0 || current >= max_per_ip {
            return None;
        }
        state.total += 1;
        state.per_ip.insert(address, current + 1);
        Some(ConnectionGuard {
            limiter: self.clone(),
            address,
        })
    }

    fn release(&self, address: Ipv4Addr) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.total = state.total.saturating_sub(1);
        if let Some(current) = state.per_ip.get_mut(&address) {
            *current = current.saturating_sub(1);
            if *current == 0 {
                state.per_ip.remove(&address);
            }
        }
    }

    #[cfg(test)]
    fn totals(&self) -> (usize, usize) {
        let state = self.state.lock().expect("connections");
        (state.total, state.per_ip.values().copied().sum())
    }
}

pub struct ConnectionGuard {
    limiter: Arc<ConnectionLimiter>,
    address: Ipv4Addr,
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.limiter.release(self.address);
    }
}

// ---------------------------------------------------------------------------
// join 限流 + 失败退避
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct JoinLimitParams {
    pub per_ip_per_min: u32,
    pub global_per_min: u32,
    pub failures_before_backoff: u32,
}

impl From<&LimitsConfig> for JoinLimitParams {
    fn from(limits: &LimitsConfig) -> Self {
        Self {
            per_ip_per_min: limits.join_per_ip_per_min,
            global_per_min: limits.join_global_per_min,
            failures_before_backoff: limits.join_failures_before_backoff,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LimitRejection {
    pub retry_after_secs: u64,
}

#[derive(Debug, Clone, Copy, Default)]
struct RateWindow {
    started: Option<Instant>,
    count: u32,
}

impl RateWindow {
    fn hit(&mut self, now: Instant, window: Duration, max: u32) -> Result<(), LimitRejection> {
        let elapsed = self
            .started
            .map(|started| now.saturating_duration_since(started))
            .unwrap_or(window);
        if self.started.is_none() || elapsed >= window {
            self.started = Some(now);
            self.count = 0;
        }
        self.count = self.count.saturating_add(1);
        if self.count > max {
            let remaining = window.saturating_sub(elapsed);
            let retry = remaining.as_secs().saturating_add(u64::from(
                remaining.subsec_nanos() > 0 || remaining.as_secs() == 0,
            ));
            return Err(LimitRejection {
                retry_after_secs: retry.max(1),
            });
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
struct IpRate {
    window: RateWindow,
    failures: u32,
    blocked_until: Option<Instant>,
}

#[derive(Debug, Default)]
struct JoinState {
    global: RateWindow,
    per_ip: HashMap<Ipv4Addr, IpRate>,
    order: VecDeque<Ipv4Addr>,
}

#[derive(Default)]
pub struct JoinLimiter {
    state: Mutex<JoinState>,
}

impl JoinLimiter {
    /// 每个 join 请求先过这里；超限直接 429，不读 body。
    pub fn begin(&self, ip: Ipv4Addr, params: JoinLimitParams) -> Result<(), LimitRejection> {
        let now = Instant::now();
        let mut state = self.state.lock().map_err(|_| LimitRejection {
            retry_after_secs: 1,
        })?;
        if !state.per_ip.contains_key(&ip) {
            if state.per_ip.len() >= MAX_TRACKED_IPS {
                if let Some(oldest) = state.order.pop_front() {
                    state.per_ip.remove(&oldest);
                }
            }
            state.order.push_back(ip);
        }
        {
            let entry = state.per_ip.entry(ip).or_default();
            if let Some(blocked_until) = entry.blocked_until {
                if blocked_until > now {
                    let remaining = blocked_until.saturating_duration_since(now);
                    return Err(LimitRejection {
                        retry_after_secs: remaining
                            .as_secs()
                            .saturating_add(u64::from(
                                remaining.subsec_nanos() > 0 || remaining.as_secs() == 0,
                            ))
                            .max(1),
                    });
                }
                entry.blocked_until = None;
            }
            entry.window.hit(now, JOIN_WINDOW, params.per_ip_per_min)?;
        }
        state.global.hit(now, JOIN_WINDOW, params.global_per_min)?;
        Ok(())
    }

    pub fn record_failure(&self, ip: Ipv4Addr, params: JoinLimitParams) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        let entry = state.per_ip.entry(ip).or_default();
        entry.failures = entry.failures.saturating_add(1);
        if entry.failures >= params.failures_before_backoff.max(1) {
            let exponent = entry
                .failures
                .saturating_sub(params.failures_before_backoff.max(1))
                .min(6);
            let delay = Duration::from_secs((1u64 << exponent).min(60));
            entry.blocked_until = Some(Instant::now() + delay);
        }
    }

    pub fn record_success(&self, ip: Ipv4Addr) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if let Some(entry) = state.per_ip.get_mut(&ip) {
            entry.failures = 0;
            entry.blocked_until = None;
        }
    }
}

// ---------------------------------------------------------------------------
// capabilities 每 IP 窗口
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
struct WindowState {
    entries: HashMap<Ipv4Addr, (Instant, u32)>,
    order: VecDeque<Ipv4Addr>,
}

pub struct WindowLimiter {
    max: u32,
    window: Duration,
    state: Mutex<WindowState>,
}

impl WindowLimiter {
    pub fn new(max: u32, window: Duration) -> Self {
        Self {
            max,
            window,
            state: Mutex::new(WindowState::default()),
        }
    }

    pub fn check(&self, ip: Ipv4Addr) -> Result<(), LimitRejection> {
        let now = Instant::now();
        let mut state = self.state.lock().map_err(|_| LimitRejection {
            retry_after_secs: 1,
        })?;
        if !state.entries.contains_key(&ip) {
            if state.entries.len() >= MAX_TRACKED_IPS {
                if let Some(oldest) = state.order.pop_front() {
                    state.entries.remove(&oldest);
                }
            }
            state.order.push_back(ip);
        }
        let (started, count) = state.entries.entry(ip).or_insert_with(|| (now, 0));
        if now.saturating_duration_since(*started) >= self.window {
            *started = now;
            *count = 0;
        }
        *count = count.saturating_add(1);
        if *count > self.max {
            let elapsed = now.saturating_duration_since(*started);
            let remaining = self.window.saturating_sub(elapsed);
            return Err(LimitRejection {
                retry_after_secs: remaining
                    .as_secs()
                    .saturating_add(u64::from(
                        remaining.subsec_nanos() > 0 || remaining.as_secs() == 0,
                    ))
                    .max(1),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderMap, HeaderValue};

    fn headers(values: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(
                "x-forwarded-for",
                HeaderValue::from_str(value).expect("value"),
            );
        }
        headers
    }

    fn cidr(raw: &str) -> Ipv4Cidr {
        Ipv4Cidr::parse(raw).expect("cidr")
    }

    #[test]
    fn xff_uses_rightmost_untrusted_hop() {
        let trusted = [cidr("127.0.0.1/32"), cidr("10.0.0.0/8")];
        let info = resolve_client(
            "127.0.0.1".parse().unwrap(),
            &headers(&["203.0.113.7, 10.1.2.3, 127.0.0.1"]),
            &trusted,
        );
        assert_eq!(info.client_ip, "203.0.113.7".parse::<IpAddr>().unwrap());
        assert!(info.forwarded);
        assert!(!info.invalid_forwarded);
    }

    #[test]
    fn xff_from_untrusted_peer_is_ignored() {
        let trusted = [cidr("10.0.0.0/8")];
        let info = resolve_client(
            "127.0.0.1".parse().unwrap(),
            &headers(&["203.0.113.7"]),
            &trusted,
        );
        assert_eq!(info.client_ip, "127.0.0.1".parse::<IpAddr>().unwrap());
        assert!(!info.forwarded);
    }

    #[test]
    fn invalid_or_multiple_xff_falls_back() {
        let trusted = [cidr("127.0.0.1/32")];
        let peer = "127.0.0.1".parse().unwrap();
        let invalid = resolve_client(peer, &headers(&["not-an-ip"]), &trusted);
        assert_eq!(invalid.client_ip, peer);
        assert!(invalid.invalid_forwarded);
        let multiple = resolve_client(peer, &headers(&["203.0.113.7", "203.0.113.8"]), &trusted);
        assert_eq!(multiple.client_ip, peer);
        assert!(multiple.invalid_forwarded);
    }

    #[test]
    fn ipv4_mapped_xff_is_normalized() {
        let trusted = [cidr("127.0.0.1/32")];
        let info = resolve_client(
            "127.0.0.1".parse().unwrap(),
            &headers(&["::ffff:203.0.113.7"]),
            &trusted,
        );
        assert_eq!(info.client_ip, "203.0.113.7".parse::<IpAddr>().unwrap());
    }

    #[test]
    fn forwarded_host_requires_trusted_peer_and_single_value() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-host",
            HeaderValue::from_static("piggy.example"),
        );
        assert_eq!(
            forwarded_host(&headers, true).expect("ok"),
            Some("piggy.example".to_string())
        );
        assert_eq!(forwarded_host(&headers, false).expect("ignored"), None);
        headers.append("x-forwarded-host", HeaderValue::from_static("evil.example"));
        assert!(forwarded_host(&headers, true).is_err());
    }

    #[test]
    fn ip_filter_accepts_exact_and_cidr() {
        let ip = Some("203.0.113.7".parse::<IpAddr>().unwrap());
        assert!(ip_filter_matches("203.0.113.7", ip));
        assert!(ip_filter_matches("203.0.113.0/24", ip));
        assert!(!ip_filter_matches("203.0.114.0/24", ip));
        assert!(!ip_filter_matches("not-an-ip", ip));
    }

    #[test]
    fn connection_limiter_releases_permits() {
        let limiter = Arc::new(ConnectionLimiter::default());
        let ip: IpAddr = "203.0.113.7".parse().unwrap();
        let first = limiter.try_acquire(ip, 2, 1).expect("first");
        assert!(limiter.try_acquire(ip, 2, 1).is_none());
        assert_eq!(limiter.totals(), (1, 1));
        drop(first);
        assert_eq!(limiter.totals(), (0, 0));
        assert!(limiter.try_acquire(ip, 2, 1).is_some());
    }

    #[test]
    fn join_limiter_enforces_per_ip_and_backoff() {
        let limiter = JoinLimiter::default();
        let ip: Ipv4Addr = "203.0.113.7".parse().unwrap();
        let params = JoinLimitParams {
            per_ip_per_min: 2,
            global_per_min: 100,
            failures_before_backoff: 100,
        };
        assert!(limiter.begin(ip, params).is_ok());
        assert!(limiter.begin(ip, params).is_ok());
        let limited = limiter.begin(ip, params).expect_err("limited");
        assert!(limited.retry_after_secs >= 1);

        let backoff_ip: Ipv4Addr = "203.0.113.8".parse().unwrap();
        let backoff = JoinLimitParams {
            per_ip_per_min: 100,
            global_per_min: 100,
            failures_before_backoff: 2,
        };
        assert!(limiter.begin(backoff_ip, backoff).is_ok());
        limiter.record_failure(backoff_ip, backoff);
        assert!(limiter.begin(backoff_ip, backoff).is_ok());
        limiter.record_failure(backoff_ip, backoff);
        let limited = limiter.begin(backoff_ip, backoff).expect_err("backoff");
        assert!(limited.retry_after_secs >= 1);
    }

    #[test]
    fn join_limiter_enforces_global_budget() {
        let limiter = JoinLimiter::default();
        let params = JoinLimitParams {
            per_ip_per_min: 100,
            global_per_min: 2,
            failures_before_backoff: 100,
        };
        assert!(limiter
            .begin("203.0.113.1".parse().unwrap(), params)
            .is_ok());
        assert!(limiter
            .begin("203.0.113.2".parse().unwrap(), params)
            .is_ok());
        assert!(limiter
            .begin("203.0.113.3".parse().unwrap(), params)
            .is_err());
    }

    #[test]
    fn capabilities_window_limits_per_ip() {
        let limiter = WindowLimiter::new(1, Duration::from_secs(60));
        let ip: Ipv4Addr = "203.0.113.7".parse().unwrap();
        assert!(limiter.check(ip).is_ok());
        assert!(limiter.check(ip).is_err());
    }
}
