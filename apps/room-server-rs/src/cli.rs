//! CLI 参数与 `apps/room-server/server.mjs` 对齐，错误信息保持中文。
//!
//! 旧参数（0.2.0）保持可用；0.3 新增 `--config`、管理面参数与子命令。
//! 参数只记录“用户显式给了什么”，优先级合并在 `config.rs` 完成。

use clap::{ArgAction, Parser};
use url::{Host, Url};

use crate::util::{is_safe_integer, js_number_from_str};

pub const DEFAULT_LISTEN: &str = "127.0.0.1";
pub const DEFAULT_PORT: u16 = 47_824;
pub const DEFAULT_ADMIN_SOCKET: &str = "/run/dsh-piggy/admin.sock";

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 发布流水线可通过 `DSH_PIGGY_ROOM_SERVER_BUILD` 注入目标平台和提交号；
/// 本地 `cargo build` 不设置时只显示 crate 版本。
const BUILD_INFO: Option<&str> = option_env!("DSH_PIGGY_ROOM_SERVER_BUILD");

pub fn build_info() -> Option<&'static str> {
    BUILD_INFO.filter(|build| !build.is_empty())
}

pub fn version_text() -> String {
    match build_info() {
        Some(build) => format!("dsh-piggy-room-server {VERSION} ({build})"),
        None => format!("dsh-piggy-room-server {VERSION}"),
    }
}

pub const HELP: &str = "\
dsh-piggy 独立房间服务器

用法：
  dsh-piggy-room-server [参数]                      旧用法：直接启动房间
  dsh-piggy-room-server serve [参数]                启动房间（推荐配合 --config）
  dsh-piggy-room-server check-config [--config 文件] [--json]
  dsh-piggy-room-server admin --socket 路径 <命令>
  dsh-piggy-room-server health --socket 路径

配置优先级：CLI 参数 > 环境变量 (DSH_PIGGY_*) > 配置文件 > 默认值。
不指定 --config 时保持 0.2 的旧 CLI 行为；指定后启用配置/审核/审计管理面。

服务参数：
  --config <文件>         TOML 配置，例如 /etc/dsh-piggy/room.toml
  --listen <地址>        监听地址，默认 127.0.0.1（交给反代时保持默认）
  --port <端口>          监听端口，默认 47824；0 表示随机
  --code <房间码>         固定 4 位房间码；不填则每次启动随机生成
  --public-url <URL>     对外地址，例如 https://piggy.example.com
  --tls-cert <文件>      直接提供 HTTPS 证书（与 --tls-key 一起）
  --tls-key <文件>       直接提供 HTTPS 私钥
  --allow-public         监听 0.0.0.0 或公网 IP 时必须显式打开
  --insecure-http        公网 http:// 时显式允许明文（测试用）
  --trust-proxy          旧别名：信任 127.0.0.1/32 的 X-Forwarded-*
  --trusted-proxies <CIDR,...>  信任的反代网段（逗号分隔）
  --no-persistent        最后一位玩家离开后关闭房间（默认不关）
  --persistent           覆盖配置文件为持久房间
  --max-players <数量>    房间人数上限（1-32）
  --idle-timeout <秒>     玩家空闲超时
  --whitelist <off|enforce>
  --data-dir <目录>       名单/审计数据目录
  --admin-socket <路径>   管理 Unix socket
  --log-format <text|json>
  --log-level <级别>
  --authority-url <URL>  本机权威进程的完整接口地址，例如 http://127.0.0.1:47825/v1/game
  --authority-secret <密钥> 旧用法：权威共享密钥（建议改用 authority.secret_file）
  -V, --version          显示版本
  -h, --help             显示帮助

管理命令：
  status | players | kick | ban | unban | banlist | whitelist | reload | health | version
  详见 `dsh-piggy-room-server admin --help`。

示例：
  # 域名 + Caddy/Nginx 反代（推荐）
  dsh-piggy-room-server serve --config /etc/dsh-piggy/room.toml

  # 公网 IP + HTTP 直连（只建议测试）
  dsh-piggy-room-server --public-url http://203.0.113.8:47824 \\
    --listen 0.0.0.0 --port 47824 --allow-public --insecure-http

  # 管理
  dsh-piggy-room-server admin --config /etc/dsh-piggy/room.toml status
";

/// 用户显式给出的覆盖值；`None` 表示“没给，交给下一层”。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliOverrides {
    pub config: Option<String>,
    pub listen: Option<String>,
    pub port: Option<u16>,
    pub code: Option<String>,
    pub public_url: Option<String>,
    pub tls_cert: Option<String>,
    pub tls_key: Option<String>,
    pub allow_public: Option<bool>,
    pub trust_proxy: Option<bool>,
    pub insecure_http: Option<bool>,
    pub persistent: Option<bool>,
    pub authority_url: Option<String>,
    pub authority_secret: Option<String>,
    pub trusted_proxies: Option<Vec<String>>,
    pub whitelist: Option<String>,
    pub data_dir: Option<String>,
    pub admin_socket: Option<String>,
    pub max_players: Option<usize>,
    pub idle_timeout_secs: Option<u64>,
    pub log_format: Option<String>,
    pub log_level: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ServeCommand {
    pub overrides: CliOverrides,
    pub help: bool,
    pub version: bool,
}

#[derive(Debug, Parser)]
#[command(
    name = "dsh-piggy-room-server",
    disable_help_flag = true,
    disable_version_flag = true,
    args_override_self = true
)]
struct ServeCli {
    #[arg(long, value_name = "文件")]
    config: Option<String>,
    #[arg(long, value_name = "地址")]
    listen: Option<String>,
    #[arg(long, value_name = "端口")]
    port: Option<String>,
    #[arg(long, value_name = "房间码")]
    code: Option<String>,
    #[arg(long = "public-url", value_name = "URL")]
    public_url: Option<String>,
    #[arg(long = "tls-cert", value_name = "文件")]
    tls_cert: Option<String>,
    #[arg(long = "tls-key", value_name = "文件")]
    tls_key: Option<String>,
    #[arg(long = "allow-public", action = ArgAction::SetTrue)]
    allow_public: bool,
    #[arg(long = "insecure-http", action = ArgAction::SetTrue)]
    insecure_http: bool,
    #[arg(long = "trust-proxy", action = ArgAction::SetTrue)]
    trust_proxy: bool,
    #[arg(long = "trusted-proxies", value_name = "CIDR", value_delimiter = ',')]
    trusted_proxies: Option<Vec<String>>,
    #[arg(long = "persistent", action = ArgAction::SetTrue, conflicts_with = "no_persistent")]
    persistent: bool,
    #[arg(long = "no-persistent", action = ArgAction::SetTrue)]
    no_persistent: bool,
    #[arg(long = "max-players", value_name = "数量")]
    max_players: Option<String>,
    #[arg(long = "idle-timeout", value_name = "秒")]
    idle_timeout: Option<String>,
    #[arg(long, value_name = "off|enforce")]
    whitelist: Option<String>,
    #[arg(long = "data-dir", value_name = "目录")]
    data_dir: Option<String>,
    #[arg(long = "admin-socket", value_name = "路径")]
    admin_socket: Option<String>,
    #[arg(long = "log-format", value_name = "text|json")]
    log_format: Option<String>,
    #[arg(long = "log-level", value_name = "级别")]
    log_level: Option<String>,
    #[arg(long = "authority-url", value_name = "URL")]
    authority_url: Option<String>,
    #[arg(long = "authority-secret", value_name = "密钥")]
    authority_secret: Option<String>,
    #[arg(short = 'V', long = "version", action = ArgAction::SetTrue)]
    version: bool,
    #[arg(short = 'h', long = "help", action = ArgAction::SetTrue)]
    help: bool,
}

impl TryFrom<ServeCli> for ServeCommand {
    type Error = String;

    fn try_from(cli: ServeCli) -> Result<Self, Self::Error> {
        let port = cli.port.as_deref().map(parse_port).transpose()?;
        let max_players = cli
            .max_players
            .as_deref()
            .map(parse_count::<usize>)
            .transpose()?;
        let idle_timeout_secs = cli
            .idle_timeout
            .as_deref()
            .map(parse_count::<u64>)
            .transpose()?;
        let persistent = if cli.persistent {
            Some(true)
        } else if cli.no_persistent {
            Some(false)
        } else {
            None
        };
        Ok(Self {
            overrides: CliOverrides {
                config: cli.config,
                listen: cli.listen,
                port,
                code: cli.code,
                public_url: cli.public_url,
                tls_cert: cli.tls_cert,
                tls_key: cli.tls_key,
                allow_public: cli.allow_public.then_some(true),
                trust_proxy: cli.trust_proxy.then_some(true),
                insecure_http: cli.insecure_http.then_some(true),
                persistent,
                authority_url: cli.authority_url,
                authority_secret: cli.authority_secret,
                trusted_proxies: cli.trusted_proxies,
                whitelist: cli.whitelist,
                data_dir: cli.data_dir,
                admin_socket: cli.admin_socket,
                max_players,
                idle_timeout_secs,
                log_format: cli.log_format,
                log_level: cli.log_level,
            },
            help: cli.help,
            version: cli.version,
        })
    }
}

pub fn parse_serve_args(argv: &[String]) -> Result<ServeCommand, String> {
    let cli = ServeCli::try_parse_from(
        std::iter::once("dsh-piggy-room-server".to_string()).chain(argv.iter().cloned()),
    )
    .map_err(|error| error.to_string())?;
    ServeCommand::try_from(cli)
}

fn parse_port(value: &str) -> Result<u16, String> {
    let number = js_number_from_str(value);
    if !is_safe_integer(number) || !(0.0..=65_535.0).contains(&number) {
        return Err("--port 必须在 0–65535".to_string());
    }
    Ok(number as u16)
}

fn parse_count<T>(value: &str) -> Result<T, String>
where
    T: TryFrom<u64>,
{
    let number = js_number_from_str(value);
    if !is_safe_integer(number) || number < 0.0 {
        return Err("数量必须是非负整数".to_string());
    }
    T::try_from(number as u64).map_err(|_| "数量超出范围".to_string())
}

#[derive(Debug, Clone)]
pub struct PublicUrl {
    pub protocol: &'static str,
    pub host: String,
    pub port: u16,
    pub origin: String,
}

pub fn parse_public_url(raw: &str) -> Result<Option<PublicUrl>, String> {
    if raw.is_empty() {
        return Ok(None);
    }
    let url = Url::parse(raw).map_err(|_| "--public-url 不是合法 URL".to_string())?;
    let protocol = match url.scheme() {
        "http" => "http",
        "https" => "https",
        _ => {
            return Err(
                "--public-url 只能写 http(s)://主机[:端口]/，不能带路径、账号或查询".to_string(),
            )
        }
    };
    if !url.username().is_empty()
        || url.password().is_some_and(|password| !password.is_empty())
        || url.query().is_some_and(|query| !query.is_empty())
        || url.fragment().is_some_and(|fragment| !fragment.is_empty())
        || (url.path() != "/" && !url.path().is_empty())
    {
        return Err(
            "--public-url 只能写 http(s)://主机[:端口]/，不能带路径、账号或查询".to_string(),
        );
    }
    let host = match url.host() {
        Some(Host::Ipv4(address)) => address.to_string(),
        Some(Host::Domain(domain)) => domain.to_ascii_lowercase(),
        // IPv6 会在 startServer 的 validRoomHost 检查里被拒绝；这里保留原文。
        Some(Host::Ipv6(address)) => format!("[{address}]"),
        None => return Err("--public-url 不是合法 URL".to_string()),
    };
    let port = url
        .port_or_known_default()
        .ok_or_else(|| "--public-url 不是合法 URL".to_string())?;
    if port == 0 {
        return Err("room advertised port is invalid".to_string());
    }
    Ok(Some(PublicUrl {
        protocol,
        host,
        port,
        origin: url.origin().ascii_serialization(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn parse_defaults() {
        let parsed = parse_serve_args(&[]).expect("defaults");
        assert_eq!(parsed.overrides, CliOverrides::default());
        assert!(!parsed.help);
        assert!(!parsed.version);
    }

    #[test]
    fn version_flag_and_text() {
        assert!(
            parse_serve_args(&args(&["--version"]))
                .expect("version")
                .version
        );
        assert!(
            parse_serve_args(&args(&["-V"]))
                .expect("version short")
                .version
        );
        assert!(version_text().contains(env!("CARGO_PKG_VERSION")));
        assert!(version_text().starts_with("dsh-piggy-room-server "));
    }

    #[test]
    fn parse_flags_and_values() {
        let parsed = parse_serve_args(&args(&[
            "--config",
            "/etc/dsh-piggy/room.toml",
            "--listen",
            "0.0.0.0",
            "--port",
            "1e3",
            "--code",
            "7k2m",
            "--public-url",
            "https://piggy.example.com",
            "--allow-public",
            "--insecure-http",
            "--trust-proxy",
            "--trusted-proxies",
            "127.0.0.1/32,10.0.0.0/8",
            "--no-persistent",
            "--max-players",
            "16",
            "--idle-timeout",
            "60",
            "--whitelist",
            "enforce",
            "--admin-socket",
            "/run/dsh-piggy/test.sock",
        ]))
        .expect("parsed");
        let overrides = parsed.overrides;
        assert_eq!(
            overrides.config.as_deref(),
            Some("/etc/dsh-piggy/room.toml")
        );
        assert_eq!(overrides.listen.as_deref(), Some("0.0.0.0"));
        assert_eq!(overrides.port, Some(1_000));
        assert_eq!(overrides.code.as_deref(), Some("7k2m"));
        assert_eq!(overrides.allow_public, Some(true));
        assert_eq!(overrides.insecure_http, Some(true));
        assert_eq!(overrides.trust_proxy, Some(true));
        assert_eq!(
            overrides.trusted_proxies,
            Some(vec!["127.0.0.1/32".to_string(), "10.0.0.0/8".to_string()])
        );
        assert_eq!(overrides.persistent, Some(false));
        assert_eq!(overrides.max_players, Some(16));
        assert_eq!(overrides.idle_timeout_secs, Some(60));
        assert_eq!(overrides.whitelist.as_deref(), Some("enforce"));
    }

    #[test]
    fn parse_rejects_bad_input() {
        assert!(parse_serve_args(&args(&["--unknown"])).is_err());
        assert!(parse_serve_args(&args(&["--port"])).is_err());
        assert!(parse_serve_args(&args(&["--port", "65536"])).is_err());
        assert!(parse_serve_args(&args(&["--port", "-1"])).is_err());
        assert!(parse_serve_args(&args(&["--max-players", "x"])).is_err());
        assert!(parse_serve_args(&args(&["--persistent", "--no-persistent"])).is_err());
        assert_eq!(parse_serve_args(&args(&["--help"])).unwrap().help, true);
    }

    #[test]
    fn public_url_normalizes_origin() {
        let parsed = parse_public_url("https://PIGGY.example.com/")
            .expect("valid")
            .expect("some");
        assert_eq!(parsed.protocol, "https");
        assert_eq!(parsed.host, "piggy.example.com");
        assert_eq!(parsed.port, 443);
        assert_eq!(parsed.origin, "https://piggy.example.com");

        let parsed = parse_public_url("http://203.0.113.8:47824")
            .expect("valid")
            .expect("some");
        assert_eq!(parsed.port, 47_824);
        assert_eq!(parsed.origin, "http://203.0.113.8:47824");

        assert!(parse_public_url("").expect("empty").is_none());
        assert!(parse_public_url("ftp://piggy.example.com").is_err());
        assert!(parse_public_url("https://piggy.example.com/path").is_err());
        assert!(parse_public_url("https://user:pass@piggy.example.com").is_err());
        assert!(parse_public_url("https://piggy.example.com/?a=1").is_err());
        assert!(parse_public_url("https://piggy.example.com/#x").is_err());
    }
}
