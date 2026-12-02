#!/usr/bin/env bash
# dsh-piggy room-base installer / operator entry point.
#
# Docker Compose is the default; --binary installs the systemd layout.
# The script never calls sudo and never changes firewall/DNS settings.
#
# Typical use:
#   sudo bash install.sh --domain piggy.example.com --yes
#   sudo bash install.sh --ip 203.0.113.8 --port 47824 --insecure-http --yes
#   sudo bash install.sh --binary --domain piggy.example.com --yes
#   sudo bash install.sh --upgrade --room-version 0.3.1 --yes
#   sudo bash install.sh --rollback --yes
#   sudo bash install.sh --backup
#   sudo bash install.sh --uninstall --yes
set -euo pipefail
umask 077

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
DEFAULT_VERSION="0.3.0"
ROOM_USER="dsh-piggy"
ADMIN_GROUP="dsh-piggy-admin"
RELEASE_BASE="${DSH_PIGGY_RELEASE_BASE:-https://github.com/CLICGGER-TYPES/dsh-piggy/releases/download}"

WORKDIR="/opt/dsh-piggy"
MODE="docker"
MODE_EXPLICIT=0
ACTION="install"
DOMAIN=""
IP=""
PORT="47824"
PORT_EXPLICIT=0
CODE=""
CLI_CODE=""
VERSION="$DEFAULT_VERSION"
VERSION_EXPLICIT=0
YES=0
DRY_RUN=0
FORCE=0
AUTHORITY=1
AUTHORITY_EXPLICIT=0
INSECURE_HTTP=0
CLI_INSECURE=0
PURGE=0
BUILD=0
BINARY_PATH=""
AUTHORITY_DIR=""
RESTORE_FILE=""
BACKUP_DIR="/var/backups/dsh-piggy"

CLI_DOMAIN=""
CLI_IP=""
EX_DOMAIN=""
EX_IP=""
EX_PORT=""
EX_VERSION=""
EX_MODE=""
EX_AUTHORITY=""
CODE_GENERATED=0
CLEANUP_PATHS=()

cleanup() {
  local path
  for path in "${CLEANUP_PATHS[@]}"; do
    if [ -n "$path" ]; then
      rm -rf "$path"
    fi
  done
}
trap cleanup EXIT

log()  { printf '[room-base] %s\n' "$*"; }
warn() { printf '[room-base] WARNING: %s\n' "$*" >&2; }
die()  { printf '[room-base] ERROR: %s\n' "$*" >&2; exit 1; }

usage() {
  cat <<'EOF'
dsh-piggy room-base installer

用法：
  install.sh [--domain <域名> | --ip <IPv4>] [--port <端口>] [--code <4位码>]
             [--no-authority] [--binary] [--dir <目录>] [--room-version <版本>]
             [--build | --binary-path <文件>] [--authority-dir <目录>]
             [--yes] [--dry-run] [--force] [--insecure-http]
  install.sh --upgrade [--room-version <版本>] [--yes]
  install.sh --rollback [--yes]
  install.sh --backup [--backup-dir <目录>]
  install.sh --restore <备份文件> [--yes]
  install.sh --uninstall [--purge] [--yes]
  install.sh --status

参数：
  --domain <域名>      域名模式：Caddy 自动 HTTPS；只开 80/443
  --ip <IPv4>          公网 IP 直连：HTTP 明文，必须同时给 --insecure-http
  --port <端口>        IP 直连端口，默认 47824；域名模式固定 47824
  --code <4位码>       固定房间码；默认保留已有或随机生成
  --no-authority       不启动左轮权威；默认启动
  --binary             裸机 systemd 模式（默认 Docker Compose）
  --docker             强制 Docker Compose 模式
  --dir <目录>         安装目录，默认 /opt/dsh-piggy
  --room-version <版本>  镜像/二进制版本，默认 0.3.0
  --build              从当前仓库本地构建镜像（仅 Docker）
  --binary-path <文件>  使用本地预编译二进制（仅 --binary）
  --authority-dir <目录> authority.mjs 所在目录（仅 --binary）
  --insecure-http      确认公网 HTTP 明文风险（IP 模式必需）
  --yes                确认执行；不加时只打印计划
  --dry-run            只打印计划
  --force              允许修改已有部署的域名/IP/端口/房间码
  --upgrade            备份后升级（Docker 换镜像；binary 换二进制）
  --rollback           回滚到上一次升级前的版本
  --backup             备份配置、secret、名单与审计
  --backup-dir <目录>  备份目录，默认 /var/backups/dsh-piggy
  --restore <文件>     从备份恢复；先自动备份当前状态
  --uninstall          停止并移除服务；默认保留数据
  --purge              与 --uninstall 一起删除数据（不可恢复）
  --status             查看服务与健康状态
  -h, --help           显示帮助

安全边界：
  - authority 只监听 127.0.0.1 / 与 room 共享 netns，不发布 47825。
  - admin 只走 Unix socket，不开 TCP/Web/RCON。
  - 公网 HTTP 默认拒绝，必须显式 --insecure-http。
  - 脚本只检查和打印防火墙命令，不自动修改 ufw/安全组/DNS。
EOF
}

need() {
  command -v "$1" >/dev/null 2>&1 || die "缺少命令：$1"
}

rand_hex() {
  if command -v openssl >/dev/null 2>&1; then
    openssl rand -hex 32
  else
    od -An -N32 -tx1 /dev/urandom | tr -d ' \n'
  fi
}

gen_code() {
  local code
  while :; do
    code="$(LC_ALL=C tr -dc '23456789ABCDEFGHJKLMNPQRSTUVWXYZ' </dev/urandom 2>/dev/null | head -c 4 || true)"
    [ "${#code}" -eq 4 ] && break
  done
  printf '%s' "$code"
}

normalize_code() {
  local value
  value="$(printf '%s' "$1" | tr '[:lower:]' '[:upper:]')"
  value="${value#PIG-}"
  printf '%s' "$value"
}

valid_ipv4() {
  local value="$1" a b c d octet
  case "$value" in
    *[!0-9.]*|.*|*.*.*.*.*|*.) return 1 ;;
  esac
  IFS=. read -r a b c d <<< "$value"
  [ -n "$a" ] && [ -n "$b" ] && [ -n "$c" ] && [ -n "$d" ] || return 1
  for octet in "$a" "$b" "$c" "$d"; do
    [ "$((10#$octet))" -ge 0 ] && [ "$((10#$octet))" -le 255 ] || return 1
  done
  return 0
}

valid_domain() {
  local value="$1"
  [ "${#value}" -le 253 ] || return 1
  case "$value" in
    *[!A-Za-z0-9.-]*|.*|*..*|*.) return 1 ;;
  esac
  [[ "$value" =~ ^[A-Za-z0-9]([A-Za-z0-9.-]*[A-Za-z0-9])?$ ]] || return 1
  return 0
}

valid_version() {
  [[ "$1" =~ ^[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?$ ]]
}

parse_args() {
  while [ $# -gt 0 ]; do
    case "$1" in
      --domain)
        [ $# -ge 2 ] || die "--domain 缺少值"
        DOMAIN="$2"; CLI_DOMAIN="$2"; shift 2 ;;
      --ip)
        [ $# -ge 2 ] || die "--ip 缺少值"
        IP="$2"; CLI_IP="$2"; shift 2 ;;
      --port)
        [ $# -ge 2 ] || die "--port 缺少值"
        PORT="$2"; PORT_EXPLICIT=1; shift 2 ;;
      --code)
        [ $# -ge 2 ] || die "--code 缺少值"
        CODE="$2"; CLI_CODE="$2"; shift 2 ;;
      --no-authority)
        AUTHORITY=0; AUTHORITY_EXPLICIT=1; shift ;;
      --with-authority)
        AUTHORITY=1; AUTHORITY_EXPLICIT=1; shift ;;
      --binary)
        MODE="binary"; MODE_EXPLICIT=1; shift ;;
      --docker)
        MODE="docker"; MODE_EXPLICIT=1; shift ;;
      --dir)
        [ $# -ge 2 ] || die "--dir 缺少值"
        WORKDIR="$2"; shift 2 ;;
      --room-version)
        [ $# -ge 2 ] || die "--room-version 缺少值"
        VERSION="$2"; VERSION_EXPLICIT=1; shift 2 ;;
      --build)
        BUILD=1; shift ;;
      --binary-path)
        [ $# -ge 2 ] || die "--binary-path 缺少值"
        BINARY_PATH="$2"; shift 2 ;;
      --authority-dir)
        [ $# -ge 2 ] || die "--authority-dir 缺少值"
        AUTHORITY_DIR="$2"; shift 2 ;;
      --insecure-http)
        INSECURE_HTTP=1; CLI_INSECURE=1; shift ;;
      --yes)
        YES=1; shift ;;
      --dry-run)
        DRY_RUN=1; shift ;;
      --force)
        FORCE=1; shift ;;
      --upgrade)
        ACTION="upgrade"; shift ;;
      --rollback)
        ACTION="rollback"; shift ;;
      --backup)
        ACTION="backup"; shift ;;
      --backup-dir)
        [ $# -ge 2 ] || die "--backup-dir 缺少值"
        BACKUP_DIR="$2"; shift 2 ;;
      --restore)
        [ $# -ge 2 ] || die "--restore 缺少备份文件路径"
        RESTORE_FILE="$2"; ACTION="restore"; shift 2 ;;
      --uninstall)
        ACTION="uninstall"; shift ;;
      --purge)
        PURGE=1; shift ;;
      --status)
        ACTION="status"; shift ;;
      -h|--help)
        usage; exit 0 ;;
      --)
        shift; break ;;
      *)
        die "未知参数：$1（--help 查看）" ;;
    esac
  done
}

resolve_workdir() {
  case "$WORKDIR" in
    /*) ;;
    *) WORKDIR="$(pwd)/$WORKDIR" ;;
  esac
  [ "$WORKDIR" != "/" ] || die "--dir 不能是 /"
}

load_existing() {
  local cli_insecure="$INSECURE_HTTP"
  if [ -f "$WORKDIR/.install-mode" ]; then
    EX_MODE="$(cat "$WORKDIR/.install-mode")"
  fi
  if [ -f "$WORKDIR/.env" ]; then
    # shellcheck disable=SC1091
    . "$WORKDIR/.env"
    EX_DOMAIN="${DSH_PIGGY_DOMAIN:-}"
    EX_IP="${PUBLIC_IP:-}"
    EX_PORT="${ROOM_PORT:-47824}"
    EX_VERSION="${ROOM_SERVER_VERSION:-}"
    EX_MODE="${INSTALL_MODE:-$EX_MODE}"
    EX_AUTHORITY="${WITH_AUTHORITY:-1}"
  fi
  if [ "$cli_insecure" -eq 1 ]; then
    INSECURE_HTTP=1
  else
    INSECURE_HTTP="${INSECURE_HTTP:-0}"
  fi
}

apply_existing() {
  if [ -n "$CLI_DOMAIN" ] && [ -n "$CLI_IP" ]; then
    die "--domain 和 --ip 只能二选一"
  fi
  if [ -n "$CLI_DOMAIN" ] || [ -n "$CLI_IP" ]; then
    if [ "$FORCE" -ne 1 ] && { [ -n "$EX_DOMAIN" ] || [ -n "$EX_IP" ]; } \
       && { [ "$CLI_DOMAIN" != "$EX_DOMAIN" ] || [ "$CLI_IP" != "$EX_IP" ]; }; then
      die "已有部署（域名=${EX_DOMAIN:-无}，IP=${EX_IP:-无}）；改模式/地址请加 --force"
    fi
    if [ -n "$CLI_DOMAIN" ]; then
      DOMAIN="$CLI_DOMAIN"
      IP=""
    else
      DOMAIN=""
      IP="$CLI_IP"
    fi
  else
    DOMAIN="$EX_DOMAIN"
    IP="$EX_IP"
  fi

  if [ "$MODE_EXPLICIT" -eq 1 ]; then
    if [ "$FORCE" -ne 1 ] && [ -n "$EX_MODE" ] && [ "$MODE" != "$EX_MODE" ]; then
      die "已有部署模式是 $EX_MODE；改模式请加 --force"
    fi
  elif [ -n "$EX_MODE" ]; then
    MODE="$EX_MODE"
  fi

  if [ "$VERSION_EXPLICIT" -eq 0 ] && [ -n "$EX_VERSION" ]; then
    VERSION="$EX_VERSION"
  fi
  if [ "$AUTHORITY_EXPLICIT" -eq 0 ] && [ -n "$EX_AUTHORITY" ]; then
    AUTHORITY="$EX_AUTHORITY"
  fi
  if [ "$PORT_EXPLICIT" -eq 0 ] && [ -n "$EX_PORT" ]; then
    PORT="$EX_PORT"
  fi
  if [ "$FORCE" -ne 1 ] && [ "$PORT_EXPLICIT" -eq 1 ] && [ -n "$EX_PORT" ] && [ "$PORT" != "$EX_PORT" ]; then
    die "已有部署端口是 $EX_PORT；改端口请加 --force"
  fi
}

resolve_code() {
  local existing=""
  if [ -f "$WORKDIR/.env" ]; then
    existing="$(sed -n 's/^ROOM_CODE=//p' "$WORKDIR/.env" | tail -n 1)"
  fi
  if [ -z "$existing" ] && [ -f "$WORKDIR/config/room.toml" ]; then
    existing="$(sed -n 's/^code = "\(.*\)"/\1/p' "$WORKDIR/config/room.toml" | head -n 1)"
  fi
  if [ -n "$CODE" ]; then
    CODE="$(normalize_code "$CODE")"
  fi
  if [ -n "$CLI_CODE" ]; then
    CLI_CODE="$(normalize_code "$CLI_CODE")"
  fi
  if [ -z "$CODE" ]; then
    CODE="$existing"
  fi
  if [ -n "$CLI_CODE" ] && [ -n "$existing" ] && [ "$CLI_CODE" != "$existing" ] && [ "$FORCE" -ne 1 ]; then
    die "已有房间码；改码请加 --force（会要求所有玩家重新加入）"
  fi
  if [ -z "$CODE" ]; then
    CODE="$(gen_code)"
    CODE_GENERATED=1
  fi
}

public_url() {
  if [ -n "$DOMAIN" ]; then
    printf 'https://%s' "$DOMAIN"
  else
    printf 'http://%s:%s' "$IP" "$PORT"
  fi
}

validate_args() {
  case "$ACTION" in
    install|upgrade|rollback|backup|restore|uninstall|status) ;;
    *) die "未知动作：$ACTION" ;;
  esac
  case "$MODE" in
    docker|binary) ;;
    *) die "未知模式：$MODE" ;;
  esac
  case "$ACTION" in
    install|upgrade|rollback)
      if [ -n "$DOMAIN" ] && [ -n "$IP" ]; then
        die "--domain 和 --ip 只能二选一"
      fi
      if [ -z "$DOMAIN" ] && [ -z "$IP" ]; then
        die "请给 --domain 或 --ip（已有部署会从 .env 读取）"
      fi
      ;;
  esac
  if [ -n "$DOMAIN" ]; then
    valid_domain "$DOMAIN" || die "域名格式不合法：$DOMAIN"
    if [ "$CLI_INSECURE" -eq 1 ]; then
      die "域名模式不应加 --insecure-http"
    fi
    INSECURE_HTTP=0
  fi
  if [ -n "$IP" ]; then
    valid_ipv4 "$IP" || die "--ip 必须是 IPv4 地址：$IP"
    if [ "$INSECURE_HTTP" -ne 1 ]; then
      die "IP 模式是 HTTP 明文；确认风险请加 --insecure-http"
    fi
  fi
  case "$PORT" in
    ''|*[!0-9]*) die "--port 必须是数字" ;;
  esac
  PORT="$((10#$PORT))"
  [ "$PORT" -ge 1 ] && [ "$PORT" -le 65535 ] || die "--port 超出范围"
  if [ -n "$IP" ] && { [ "$PORT" -eq 80 ] || [ "$PORT" -eq 443 ]; }; then
    die "公网 HTTP 不要用 80/443；请用 47824 或带域名的 HTTPS"
  fi
  if [ "$MODE" = binary ] && [ -n "$IP" ] && [ "$PORT" -lt 1024 ]; then
    die "binary 模式不能监听 <1024 端口（服务无 CAP_NET_BIND_SERVICE）；请用 47824 或更高端口"
  fi
  if [ -n "$DOMAIN" ] && [ "$PORT" -ne 47824 ]; then
    warn "域名模式固定内部端口 47824；忽略 --port $PORT"
    PORT=47824
  fi
  if [ -n "$CODE" ]; then
    [[ "$CODE" =~ ^[23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{4}$ ]] \
      || die "房间码必须是 4 位（字符集 23456789ABCDEFGHJKLMNPQRSTUVWXYZ）"
  fi
  valid_version "$VERSION" || die "版本号不合法：$VERSION"
  if [ "$MODE" = binary ] && [ "$BUILD" -eq 1 ]; then
    die "--build 只用于 Docker 模式"
  fi
  if [ "$ACTION" = restore ] && [ -z "$RESTORE_FILE" ]; then
    die "--restore 需要备份文件路径"
  fi
}

print_plan() {
  local code_text="$CODE"
  local public_text
  local authority_text
  if [ "$CODE_GENERATED" -eq 1 ]; then
    code_text="（随机生成）"
  fi
  if [ -n "$DOMAIN" ] || [ -n "$IP" ]; then
    public_text="$(public_url)"
  else
    public_text="（沿用现有配置）"
  fi
  if [ "$AUTHORITY" -eq 1 ]; then
    authority_text="启用（127.0.0.1:47825）"
  else
    authority_text="禁用"
  fi
  cat <<EOF
[room-base] 计划（dry-run；加 --yes 执行）
  动作:       $ACTION
  模式:       $MODE
  安装目录:   $WORKDIR
  域名:       ${DOMAIN:-（无）}
  公网 IP:    ${IP:-（无）}
  端口:       $PORT
  房间码:     $code_text
  authority:  $authority_text
  版本:       $VERSION
  公开地址:   $public_text
  安全提示:   $([ -n "$IP" ] && printf 'HTTP 明文，仅测试/临时使用' || printf 'Caddy 自动 HTTPS')，防火墙不会被自动修改
EOF
  if [ "$ACTION" = restore ]; then
    printf '  备份文件:   %s\n' "$RESTORE_FILE"
  fi
  if [ "$ACTION" = uninstall ] && [ "$PURGE" -eq 1 ]; then
    printf '  清理范围:   删除容器卷和安装目录（不可恢复）\n'
  fi
}

require_root() {
  [ "$(id -u)" -eq 0 ] || die "需要 root：请用 sudo bash $0 ...（脚本不会自己调用 sudo）"
}

check_os() {
  if [ -r /etc/os-release ]; then
    local os_id
    os_id="$(sed -n 's/^ID=//p' /etc/os-release | tr -d '"' | sed -n '1p')"
    case "$os_id" in
      ubuntu|debian) ;;
      *) warn "未在 Ubuntu/Debian 上验证（检测到 ${os_id:-unknown}）" ;;
    esac
  else
    warn "缺少 /etc/os-release；按 Linux 继续"
  fi
  case "$(uname -m)" in
    x86_64|aarch64|arm64) ;;
    *) warn "未验证的架构：$(uname -m)" ;;
  esac
}

check_docker() {
  need docker
  docker compose version >/dev/null 2>&1 || die "需要 Docker Compose v2（docker compose）"
  docker info >/dev/null 2>&1 || die "Docker daemon 不可用；请先启动 Docker"
}

check_binary_tools() {
  need systemctl
  need install
  need tar
  need sha256sum
  if [ -z "$BINARY_PATH" ]; then
    need curl
  fi
  if [ "$AUTHORITY" -eq 1 ]; then
    need node
    local node_bin node_major
    node_bin="$(command -v node)"
    case "$node_bin" in
      /home/*|/root/*) die "Node 在 home 目录，systemd ProtectHome 无法读取；请用系统级 Node 20/22" ;;
    esac
    node_major="$(node -p 'process.versions.node.split(".")[0]')"
    [ "$node_major" -ge 20 ] || die "authority 需要 Node.js 20+（当前 $(node --version)）"
    if [ "$node_major" -gt 22 ]; then
      warn "Node $(node --version) 未验证；建议 20/22"
    fi
  fi
  if ! ps -p 1 -o comm= 2>/dev/null | grep -q systemd; then
    warn "PID 1 不是 systemd；--binary 需要 systemd 环境"
  fi
}

port_in_use() {
  local port="$1"
  if command -v ss >/dev/null 2>&1; then
    [ -n "$(ss -H -ltn "sport = :$port" 2>/dev/null || true)" ]
  elif command -v netstat >/dev/null 2>&1; then
    netstat -ltn 2>/dev/null | awk '{print $4}' | grep -q ":$port\$"
  else
    return 1
  fi
}

check_ports() {
  [ "$ACTION" = install ] || return 0
  [ ! -f "$WORKDIR/.env" ] || return 0
  local ports=()
  if [ "$MODE" = docker ] && [ -n "$DOMAIN" ]; then
    ports=(80 443)
  else
    ports=("$PORT")
  fi
  local used
  for used in "${ports[@]}"; do
    if port_in_use "$used"; then
      die "端口 $used 已被占用；请先停掉占用进程（ss -lntp）"
    fi
  done
}

check_dns() {
  [ -n "$DOMAIN" ] || return 0
  case "$ACTION" in install|upgrade) ;; *) return 0 ;; esac
  if command -v getent >/dev/null 2>&1; then
    if getent ahostsv4 "$DOMAIN" >/dev/null 2>&1; then
      log "DNS: $DOMAIN -> $(getent ahostsv4 "$DOMAIN" | awk 'NR==1{print $1}')"
    else
      warn "DNS 没有解析到 IPv4：$DOMAIN；Caddy 申请证书会失败"
    fi
  else
    warn "缺少 getent，跳过 DNS 检查；请确认 $DOMAIN 指向本机"
  fi
}

check_disk() {
  local available
  available="$(df -Pk /var 2>/dev/null | awk 'NR==2{print $4}' || true)"
  if [ -n "$available" ] && [ "$available" -lt 1048576 ]; then
    warn "/var 剩余空间不足 1 GiB；备份/审计可能写失败"
  fi
}

prepare_common() {
  install -d -m 0755 "$WORKDIR"
  install -d -m 0700 "$BACKUP_DIR"
}

prepare_docker() {
  install -d -m 0755 "$WORKDIR/config" "$WORKDIR/secrets" "$WORKDIR/systemd"
}

prepare_binary() {
  install -d -m 0755 "$WORKDIR/apps" "$WORKDIR/src/extensions/roulette"
  install -d -m 0750 /etc/dsh-piggy
  install -d -m 0750 /var/lib/dsh-piggy
  install -d -m 0755 /run/dsh-piggy
}

copy_file() {
  local src="$1" dst="$2" mode="$3"
  [ -f "$src" ] || return 0
  if [ -e "$dst" ] && [ "$src" -ef "$dst" ]; then
    chmod "$mode" "$dst"
    return 0
  fi
  install -m "$mode" "$src" "$dst"
}

copy_systemd_units() {
  local unit
  install -d -m 0755 "$WORKDIR/systemd"
  for unit in "$SCRIPT_DIR"/systemd/*.service "$SCRIPT_DIR"/systemd/*.timer; do
    [ -f "$unit" ] || continue
    copy_file "$unit" "$WORKDIR/systemd/$(basename "$unit")" 0644
  done
}

copy_assets() {
  local file
  local required
  for required in compose.yaml compose.ip.yaml compose.https.yaml Caddyfile; do
    [ -f "$SCRIPT_DIR/$required" ] || die "安装包缺少 $required"
  done
  for file in \
    compose.yaml compose.ip.yaml compose.https.yaml compose.build.yaml \
    Caddyfile config.example.toml .env.example \
    Dockerfile.room Dockerfile.authority \
    entrypoint-room.sh entrypoint-authority.sh; do
    copy_file "$SCRIPT_DIR/$file" "$WORKDIR/$file" 0644
  done
  copy_file "$SCRIPT_DIR/install.sh" "$WORKDIR/install.sh" 0755
  copy_file "$SCRIPT_DIR/../README.md" "$WORKDIR/README.md" 0644
  copy_systemd_units
}

create_user() {
  getent group "$ROOM_USER" >/dev/null 2>&1 || groupadd --system "$ROOM_USER"
  getent group "$ADMIN_GROUP" >/dev/null 2>&1 || groupadd --system "$ADMIN_GROUP"
  if ! getent passwd "$ROOM_USER" >/dev/null 2>&1; then
    useradd --system --gid "$ROOM_USER" --home-dir /var/lib/dsh-piggy \
      --no-create-home --shell /usr/sbin/nologin "$ROOM_USER"
  fi
  usermod -aG "$ADMIN_GROUP" "$ROOM_USER"
}

write_env() {
  local compose_file="" profiles="" bind="0.0.0.0"
  if [ -n "$DOMAIN" ]; then
    bind="127.0.0.1"
  fi
  if [ "$MODE" = docker ]; then
    if [ -n "$DOMAIN" ]; then
      compose_file="compose.yaml:compose.https.yaml"
      profiles="https"
    else
      compose_file="compose.yaml:compose.ip.yaml"
    fi
    if [ "$AUTHORITY" -eq 1 ]; then
      profiles="${profiles:+$profiles,}authority"
    fi
  fi
  local tmp="$WORKDIR/.env.tmp.$$"
  cat > "$tmp" <<EOF
# Generated by install.sh. Do not commit; contains deployment-specific values.
COMPOSE_PROJECT_NAME=dsh-piggy
COMPOSE_FILE=$compose_file
COMPOSE_PROFILES=$profiles
ROOM_SERVER_VERSION=$VERSION
ROOM_BIND=$bind
ROOM_PORT=$PORT
DSH_PIGGY_DOMAIN=$DOMAIN
PUBLIC_IP=$IP
PUBLIC_URL=$(public_url)
ROOM_CODE=$CODE
INSECURE_HTTP=$INSECURE_HTTP
INSTALL_MODE=$MODE
WITH_AUTHORITY=$AUTHORITY
EOF
  chmod 0600 "$tmp"
  mv -f "$tmp" "$WORKDIR/.env"
}

write_config() {
  local config_path="$1"
  local listen="127.0.0.1"
  local allow_public="false"
  local insecure="false"
  local trusted='["127.0.0.1/32"]'
  local internal_port="47824"
  local authority_url=""
  local authority_secret=""
  local log_format="text"

  if [ -n "$IP" ]; then
    listen="0.0.0.0"
    allow_public="true"
    insecure="true"
    trusted='[]'
    if [ "$MODE" = binary ]; then
      internal_port="$PORT"
    fi
  fi
  if [ "$MODE" = docker ]; then
    log_format="json"
  fi
  if [ "$AUTHORITY" -eq 1 ]; then
    authority_url="http://127.0.0.1:47825/v1/game"
    if [ "$MODE" = docker ]; then
      authority_secret="/run/secrets/authority_secret"
    else
      authority_secret="/etc/dsh-piggy/authority.secret"
    fi
  fi

  local tmp="$config_path.tmp.$$"
  cat > "$tmp" <<EOF
# Generated by install.sh for $MODE / $( [ -n "$DOMAIN" ] && printf 'domain' || printf 'ip' ).
[server]
listen = "$listen"
port = $internal_port
public_url = "$(public_url)"
allow_public = $allow_public
insecure_http = $insecure
trusted_proxies = $trusted
shutdown_grace_secs = 10

[room]
code = "$CODE"
persistent = true
max_players = 32
idle_timeout_secs = 45
state_persist = false

[tls]
cert = ""
key = ""

[moderation]
data_dir = "/var/lib/dsh-piggy"
whitelist = "off"
identity = "soft"
whitelist_match = "machine"
revalidate_on_reload = false
ban_message = "你已被房主封禁"
expose_identity_hint = true

[limits]
max_connections = 256
max_connections_per_ip = 16
join_per_ip_per_min = 20
join_global_per_min = 120
join_failures_before_backoff = 10
requests_per_second_per_player = 30
game_per_second_per_player = 20

[admin]
socket = "/run/dsh-piggy/admin.sock"
audit_log = "/var/lib/dsh-piggy/audit.log"
audit_retention_days = 30
audit_max_bytes = 104857600
socket_mode = "0660"
socket_group = "$ADMIN_GROUP"

[authority]
url = "$authority_url"
secret_file = "$authority_secret"
timeout_secs = 5

[logging]
format = "$log_format"
level = "info"
log_client_ip = true
EOF
  chmod 0640 "$tmp"
  mv -f "$tmp" "$config_path"
}

write_secret() {
  local secret_path="$1"
  if [ ! -d "$(dirname "$secret_path")" ]; then
    install -d -m 0755 "$(dirname "$secret_path")"
  fi
  if [ ! -s "$secret_path" ]; then
    ( rand_hex ) > "$secret_path"
    log "已生成 authority secret"
  else
    log "保留已有 authority secret"
  fi
  chmod 0600 "$secret_path"
  if [ "$MODE" = docker ]; then
    chown 10001:10001 "$secret_path" || warn "chown secret 失败；容器可能无法读取"
  else
    chown "$ROOM_USER:$ROOM_USER" "$secret_path" || warn "chown secret 失败"
  fi
}

finalize_config_owner() {
  local config_path="$1"
  if [ "$MODE" = docker ]; then
    chown 10001:10001 "$config_path" || warn "chown room.toml 失败；容器可能无法读取"
  else
    chown "root:$ROOM_USER" "$config_path" || warn "chown room.toml 失败"
  fi
}

write_metadata() {
  printf '%s\n' "$MODE" > "$WORKDIR/.install-mode"
  printf '%s\n' "$VERSION" > "$WORKDIR/.version"
  chmod 0600 "$WORKDIR/.install-mode" "$WORKDIR/.version"
}

build_local_images() {
  local repo_root
  repo_root="$(cd "$SCRIPT_DIR/../../../.." 2>/dev/null && pwd || true)"
  [ -n "$repo_root" ] && [ -f "$repo_root/apps/room-server-rs/Cargo.toml" ] \
    || die "--build 只能在仓库目录中使用（找不到仓库根）"
  docker build \
    -f "$repo_root/apps/room-server-rs/deploy/room-base/Dockerfile.room" \
    -t "ghcr.io/clicgger-types/dsh-piggy-room-server:$VERSION" "$repo_root"
  if [ "$AUTHORITY" -eq 1 ]; then
    docker build \
      -f "$repo_root/apps/room-server-rs/deploy/room-base/Dockerfile.authority" \
      -t "ghcr.io/clicgger-types/dsh-piggy-room-authority:$VERSION" "$repo_root"
  fi
}

compose() {
  ( cd "$WORKDIR" && docker compose "$@" )
}

wait_docker_health() {
  local cid status
  cid="$(compose ps -q room 2>/dev/null || true)"
  [ -n "$cid" ] || return 1
  for _ in $(seq 1 30); do
    status="$(docker inspect -f '{{if .State.Health}}{{.State.Health.Status}}{{else}}{{.State.Status}}{{end}}' "$cid" 2>/dev/null || printf 'unknown')"
    case "$status" in
      healthy) log "room 健康检查通过"; return 0 ;;
      unhealthy) warn "room 健康检查失败"; return 1 ;;
      running) log "room 运行中（镜像未定义 healthcheck）"; return 0 ;;
    esac
    sleep 2
  done
  warn "等待 room health 超时"
  return 1
}

wait_authority_health() {
  [ "$AUTHORITY" -eq 1 ] || return 0
  local cid status
  cid="$(compose ps -q authority 2>/dev/null || true)"
  [ -n "$cid" ] || { warn "authority 容器未启动"; return 1; }
  for _ in $(seq 1 20); do
    status="$(docker inspect -f '{{if .State.Health}}{{.State.Health.Status}}{{else}}{{.State.Status}}{{end}}' "$cid" 2>/dev/null || printf 'unknown')"
    case "$status" in
      healthy) log "authority 健康检查通过"; return 0 ;;
      unhealthy) warn "authority 健康检查失败"; return 1 ;;
      running) return 0 ;;
    esac
    sleep 2
  done
  warn "等待 authority health 超时"
  return 1
}

summary_docker() {
  local invite admin logs ports firewall upgrade rollback backup
  invite="$(public_url)/#PIG-$CODE"
  admin="cd $WORKDIR && docker compose exec room dsh-piggy-room-server admin --socket /run/dsh-piggy/admin.sock"
  logs="cd $WORKDIR && docker compose logs -f room"
  upgrade="sudo $WORKDIR/install.sh --upgrade --room-version <新版本> --yes"
  rollback="sudo $WORKDIR/install.sh --rollback --yes"
  backup="sudo $WORKDIR/install.sh --backup"
  if [ -n "$DOMAIN" ]; then
    ports="公网 80/443（Caddy）"
    firewall="sudo ufw allow 80/tcp && sudo ufw allow 443/tcp"
  else
    ports="公网 $PORT/tcp（HTTP 明文）"
    firewall="sudo ufw allow $PORT/tcp"
  fi
  cat <<EOF

[room-base] 安装完成（Docker）
  房间码:     PIG-$CODE
  邀请串:     $invite
  客户端填:   $([ -n "$DOMAIN" ] && printf '%s' "$DOMAIN" || printf '%s:%s' "$IP" "$PORT") + PIG-$CODE
  端口:       $ports
  authority:  $([ "$AUTHORITY" -eq 1 ] && printf '已启用；仅 127.0.0.1:47825，不发布' || printf '未启用')
  管理:       $admin status
             $admin players
             $admin kick --player-id <id> --reason "..."
  日志:       $logs
  备份:       $backup
  升级:       $upgrade
  回滚:       $rollback
  防火墙:     $firewall
  注意:       脚本没有修改防火墙/云安全组/DNS；请自行确认。
              公网 HTTP 只建议临时测试；长期请用 --domain + HTTPS。
              authority 与 admin 都不对公网开放；admin 走 Unix socket/SSH。
EOF
}

download_binary() {
  local arch asset base tmp package
  case "$(uname -m)" in
    x86_64) arch="x86_64" ;;
    aarch64|arm64) arch="aarch64" ;;
    *) die "没有该架构的预编译包：$(uname -m)" ;;
  esac
  asset="dsh-piggy-room-server-$VERSION-linux-$arch.tar.gz"
  base="$RELEASE_BASE/room-server-v$VERSION"
  tmp="$(mktemp -d "${TMPDIR:-/tmp}/dsh-piggy-download.XXXXXX")"
  CLEANUP_PATHS+=("$tmp")
  log "下载 $asset"
  curl -fL --retry 3 --connect-timeout 10 -o "$tmp/$asset" "$base/$asset"
  curl -fL --retry 3 --connect-timeout 10 -o "$tmp/SHA256SUMS" "$base/SHA256SUMS"
  ( cd "$tmp" && sha256sum -c --ignore-missing SHA256SUMS )
  tar -xzf "$tmp/$asset" -C "$tmp"
  package="$tmp/dsh-piggy-room-server-$VERSION-linux-$arch/dsh-piggy-room-server"
  [ -x "$package" ] || die "预编译包内找不到二进制：$package"
  "$package" --version >/dev/null 2>&1 || die "预编译二进制无法执行或缺少 --version"
  install -m 0755 "$package" /usr/local/bin/dsh-piggy-room-server
}

install_binary() {
  if [ -n "$BINARY_PATH" ]; then
    [ -f "$BINARY_PATH" ] || die "找不到 --binary-path 文件：$BINARY_PATH"
    "$BINARY_PATH" --version >/dev/null 2>&1 \
      || die "--binary-path 无法执行或缺少 --version：$BINARY_PATH"
    copy_file "$BINARY_PATH" /usr/local/bin/dsh-piggy-room-server 0755
  else
    download_binary
  fi
  /usr/local/bin/dsh-piggy-room-server --version >/dev/null 2>&1 \
    || die "二进制无法执行或缺少 --version"
  if ! /usr/local/bin/dsh-piggy-room-server serve --help >/dev/null 2>&1; then
    warn "该二进制没有 serve 子命令；room-base 需要 room-server 0.3.0+"
  fi
}

find_authority_dir() {
  if [ -n "$AUTHORITY_DIR" ]; then
    [ -f "$AUTHORITY_DIR/authority.mjs" ] || die "--authority-dir 下没有 authority.mjs"
    printf '%s' "$AUTHORITY_DIR"
    return 0
  fi
  if [ -f "$SCRIPT_DIR/../../../room-authority/authority.mjs" ]; then
    ( cd "$SCRIPT_DIR/../../../room-authority" && pwd )
    return 0
  fi
  # Release bundle layout: <pkg>/deploy/room-base plus <pkg>/apps/room-authority.
  if [ -f "$SCRIPT_DIR/../../apps/room-authority/authority.mjs" ]; then
    ( cd "$SCRIPT_DIR/../../apps/room-authority" && pwd )
    return 0
  fi
  if [ -f "$WORKDIR/apps/room-authority/authority.mjs" ]; then
    printf '%s' "$WORKDIR/apps/room-authority"
    return 0
  fi
  if [ -f /opt/dsh-piggy/apps/room-authority/authority.mjs ]; then
    printf '%s' /opt/dsh-piggy/apps/room-authority
    return 0
  fi
  return 1
}

install_authority() {
  local source online
  source="$(find_authority_dir || true)"
  if [ -z "$source" ]; then
    die "找不到 authority.mjs；请用 --authority-dir 指定源码目录，或加 --no-authority"
  fi
  online="$source/../../src/extensions/roulette/online.js"
  [ -f "$online" ] || die "找不到 $online；authority 源码不完整"
  install -d -m 0755 "$WORKDIR/apps/room-authority" "$WORKDIR/src/extensions/roulette"
  copy_file "$source/authority.mjs" "$WORKDIR/apps/room-authority/authority.mjs" 0644
  copy_file "$source/authority-core.mjs" "$WORKDIR/apps/room-authority/authority-core.mjs" 0644
  copy_file "$online" "$WORKDIR/src/extensions/roulette/online.js" 0644
}

write_authority_env() {
  local secret
  secret="$(cat /etc/dsh-piggy/authority.secret)"
  printf 'ROOM_AUTHORITY_SECRET=%s\n' "$secret" > /etc/dsh-piggy/authority.env
  chmod 0600 /etc/dsh-piggy/authority.env
  chown "root:$ROOM_USER" /etc/dsh-piggy/authority.env || warn "chown authority.env 失败"
}

install_units() {
  local unit node_bin
  install -d -m 0755 /etc/systemd/system
  for unit in dsh-piggy-room.service dsh-piggy-room@.service \
              dsh-piggy-backup.service dsh-piggy-backup.timer; do
    [ -f "$SCRIPT_DIR/systemd/$unit" ] || die "缺少 systemd 单元：$unit"
    sed -e "s|/opt/dsh-piggy|$WORKDIR|g" \
      "$SCRIPT_DIR/systemd/$unit" > "/etc/systemd/system/$unit"
    chmod 0644 "/etc/systemd/system/$unit"
  done
  if [ "$AUTHORITY" -eq 1 ]; then
    node_bin="$(command -v node || true)"
    [ -n "$node_bin" ] || die "找不到 node"
    unit="dsh-piggy-authority.service"
    [ -f "$SCRIPT_DIR/systemd/$unit" ] || die "缺少 systemd 单元：$unit"
    sed -e "s|/usr/bin/node|$node_bin|g" -e "s|/opt/dsh-piggy|$WORKDIR|g" \
      "$SCRIPT_DIR/systemd/$unit" > "/etc/systemd/system/$unit"
    chmod 0644 "/etc/systemd/system/$unit"
  fi
  copy_file "$SCRIPT_DIR/install.sh" "$WORKDIR/install.sh" 0755
}

wait_systemd_active() {
  local unit="$1"
  for _ in $(seq 1 20); do
    if systemctl is-active --quiet "$unit"; then
      return 0
    fi
    sleep 1
  done
  return 1
}

start_binary() {
  systemctl daemon-reload
  if [ "$AUTHORITY" -eq 1 ]; then
    systemctl enable dsh-piggy-authority.service
    systemctl restart dsh-piggy-authority.service
    wait_systemd_active dsh-piggy-authority.service || warn "authority 未进入 active；查看 journalctl -u dsh-piggy-authority"
  else
    systemctl disable --now dsh-piggy-authority.service >/dev/null 2>&1 || true
  fi
  systemctl enable dsh-piggy-room.service
  if ! systemctl restart dsh-piggy-room.service; then
    journalctl -u dsh-piggy-room.service -n 80 --no-pager || true
    return 1
  fi
  if ! wait_systemd_active dsh-piggy-room.service; then
    journalctl -u dsh-piggy-room.service -n 80 --no-pager || true
    return 1
  fi
  systemctl enable --now dsh-piggy-backup.timer
  log "systemd 服务已启动"
  return 0
}

summary_binary() {
  local invite ports firewall backup upgrade rollback
  invite="$(public_url)/#PIG-$CODE"
  if [ -n "$DOMAIN" ]; then
    ports="本机 127.0.0.1:47824；由 Caddy/Nginx 终止 TLS"
    firewall="放行 80/443（由你的反代决定）；不要放行 47824/47825"
  else
    ports="公网 $PORT/tcp（HTTP 明文）"
    firewall="sudo ufw allow $PORT/tcp"
  fi
  backup="sudo $WORKDIR/install.sh --backup"
  upgrade="sudo $WORKDIR/install.sh --upgrade --room-version <新版本> --yes"
  rollback="sudo $WORKDIR/install.sh --rollback --yes"
  cat <<EOF

[room-base] 安装完成（systemd / binary）
  房间码:     PIG-$CODE
  邀请串:     $invite
  客户端填:   $([ -n "$DOMAIN" ] && printf '%s' "$DOMAIN" || printf '%s:%s' "$IP" "$PORT") + PIG-$CODE
  监听:       $ports
  authority:  $([ "$AUTHORITY" -eq 1 ] && printf '已启用；仅 127.0.0.1:47825' || printf '未启用')
  管理:       sudo /usr/local/bin/dsh-piggy-room-server admin --socket /run/dsh-piggy/admin.sock status
              sudo /usr/local/bin/dsh-piggy-room-server admin --socket /run/dsh-piggy/admin.sock players
  服务:       systemctl status dsh-piggy-room
  日志:       journalctl -u dsh-piggy-room -f
  备份:       $backup（每日 03:30 UTC 由 timer 自动执行）
  升级:       $upgrade
  回滚:       $rollback
  防火墙:     $firewall
  管理员组:   sudo usermod -aG $ADMIN_GROUP <你的用户>（重新登录后生效）
  注意:       脚本没有修改防火墙/云安全组/DNS；域名模式需要你自行配置 Caddy/Nginx。
              公网 HTTP 只建议临时测试；长期请用 --domain + HTTPS。
EOF
}

do_install_docker() {
  prepare_docker
  copy_assets
  write_env
  write_config "$WORKDIR/config/room.toml"
  finalize_config_owner "$WORKDIR/config/room.toml"
  write_secret "$WORKDIR/secrets/authority.secret"
  write_metadata
  rm -f "$WORKDIR/.previous-version"
  compose config --quiet || die "compose 配置校验失败"
  if [ "$BUILD" -eq 1 ]; then
    build_local_images
  else
    log "拉取镜像（$VERSION）"
    compose pull
  fi
  log "启动容器"
  compose up -d --remove-orphans
  wait_docker_health || {
    compose logs --tail=100 room || true
    die "room 健康检查未通过；容器保留以便排查"
  }
  wait_authority_health || true
  summary_docker
}

do_install_binary() {
  prepare_binary
  create_user
  copy_file "$SCRIPT_DIR/install.sh" "$WORKDIR/install.sh" 0755
  copy_file "$SCRIPT_DIR/../README.md" "$WORKDIR/README.md" 0644
  copy_systemd_units
  install_binary
  if [ "$AUTHORITY" -eq 1 ]; then
    install_authority
  fi
  write_config /etc/dsh-piggy/room.toml
  finalize_config_owner /etc/dsh-piggy/room.toml
  write_secret /etc/dsh-piggy/authority.secret
  if [ "$AUTHORITY" -eq 1 ]; then
    write_authority_env
  fi
  write_env
  install_units
  write_metadata
  rm -f "$WORKDIR/.previous-version"
  start_binary || die "room 启动失败；查看 journalctl -u dsh-piggy-room"
  summary_binary
}

backup_dir_ready() {
  install -d -m 0700 "$BACKUP_DIR"
}

do_backup() {
  local stamp out tmp cid
  backup_dir_ready
  stamp="$(date -u +%Y%m%d-%H%M%S)"
  out="$BACKUP_DIR/dsh-piggy-$stamp.tar.gz"
  if [ -e "$out" ]; then
    out="$BACKUP_DIR/dsh-piggy-$stamp-$$.tar.gz"
  fi
  [ ! -e "$out" ] || die "备份文件已存在：$out"
  tmp="$(mktemp -d "${TMPDIR:-/tmp}/dsh-piggy-backup.XXXXXX")"
  CLEANUP_PATHS+=("$tmp")

  if [ "$MODE" = docker ]; then
    [ -f "$WORKDIR/.env" ] || die "找不到 $WORKDIR/.env；先安装"
    mkdir -p "$tmp/host" "$tmp/data"
    local item
    for item in config secrets .env compose.yaml compose.ip.yaml compose.https.yaml compose.build.yaml Caddyfile install.sh; do
      [ -e "$WORKDIR/$item" ] && cp -a "$WORKDIR/$item" "$tmp/host/"
    done
    cid="$(compose ps -q room 2>/dev/null || true)"
    if [ -n "$cid" ]; then
      if ! docker cp "$cid:/var/lib/dsh-piggy/." "$tmp/data/" 2>/dev/null; then
        warn "容器数据复制失败；备份只包含 host 配置"
      fi
    else
      warn "room 容器未运行；备份只包含 host 配置"
    fi
  else
    [ -d /etc/dsh-piggy ] || die "找不到 /etc/dsh-piggy；先安装"
    mkdir -p "$tmp/etc" "$tmp/var" "$tmp/work"
    cp -a /etc/dsh-piggy "$tmp/etc/dsh-piggy"
    if [ -d /var/lib/dsh-piggy ]; then
      cp -a /var/lib/dsh-piggy "$tmp/var/dsh-piggy"
    else
      mkdir -p "$tmp/var/dsh-piggy"
    fi
    # Deployment metadata lives in the install dir, not /etc. Keep it so a
    # restore can recover the mode/version/authority choice.
    for item in .env .install-mode .version; do
      if [ -f "$WORKDIR/$item" ]; then
        cp -a "$WORKDIR/$item" "$tmp/work/$item"
      fi
    done
  fi

  {
    printf 'created_at=%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
    printf 'mode=%s\n' "$MODE"
    printf 'version=%s\n' "$VERSION"
    printf 'authority=%s\n' "$AUTHORITY"
    printf 'public_url=%s\n' "$(public_url)"
    printf 'layout=%s\n' "$([ "$MODE" = docker ] && printf host-data || printf etc-var)"
  } > "$tmp/manifest.txt"

  tar -C "$tmp" -czf "$out" .
  chmod 0600 "$out"
  find "$BACKUP_DIR" -maxdepth 1 -type f -name 'dsh-piggy-*.tar.gz' -mtime +30 -delete 2>/dev/null || true
  log "备份: $out"
}

do_upgrade_docker() {
  local old_version
  old_version="$(sed -n 's/^ROOM_SERVER_VERSION=//p' "$WORKDIR/.env" | tail -n 1)"
  [ -n "$old_version" ] || old_version="$VERSION"
  log "当前版本 $old_version；目标版本 $VERSION"
  do_backup
  printf '%s\n' "$old_version" > "$WORKDIR/.previous-version"
  chmod 0600 "$WORKDIR/.previous-version"
  copy_assets
  write_env
  if [ "$BUILD" -eq 1 ]; then
    build_local_images
  else
    compose pull
  fi
  compose up -d --remove-orphans
  if ! wait_docker_health; then
    compose logs --tail=100 room || true
    die "升级后健康检查失败；可执行 sudo $WORKDIR/install.sh --rollback --yes"
  fi
  wait_authority_health || true
  write_metadata
  summary_docker
}

do_upgrade_binary() {
  local old_version previous
  old_version="$(cat "$WORKDIR/.version" 2>/dev/null || printf '%s' "$VERSION")"
  previous="/usr/local/bin/dsh-piggy-room-server.previous"
  log "当前版本 $old_version；目标版本 $VERSION"
  do_backup
  printf '%s\n' "$old_version" > "$WORKDIR/.previous-version"
  chmod 0600 "$WORKDIR/.previous-version"
  if [ -x /usr/local/bin/dsh-piggy-room-server ]; then
    cp -a /usr/local/bin/dsh-piggy-room-server "$previous"
  fi
  install_binary
  copy_systemd_units
  install_units
  write_env
  write_metadata
  if ! start_binary; then
    warn "升级后启动失败，尝试恢复旧二进制"
    if [ -x "$previous" ]; then
      install -m 0755 "$previous" /usr/local/bin/dsh-piggy-room-server
      VERSION="$old_version"
      write_env
      write_metadata
      start_binary || true
    fi
    die "升级失败"
  fi
  summary_binary
}

do_rollback_docker() {
  local previous current
  previous="$(cat "$WORKDIR/.previous-version" 2>/dev/null || true)"
  [ -n "$previous" ] || die "没有 .previous-version；只能回滚到上一次 --upgrade 之前"
  current="$(sed -n 's/^ROOM_SERVER_VERSION=//p' "$WORKDIR/.env" | tail -n 1)"
  log "回滚 $current -> $previous"
  do_backup
  VERSION="$previous"
  write_env
  compose pull
  compose up -d --remove-orphans
  if ! wait_docker_health; then
    compose logs --tail=100 room || true
    die "回滚后健康检查失败；请检查镜像/日志"
  fi
  wait_authority_health || true
  printf '%s\n' "$current" > "$WORKDIR/.previous-version"
  write_metadata
  summary_docker
}

do_rollback_binary() {
  local previous old_version
  previous="/usr/local/bin/dsh-piggy-room-server.previous"
  [ -x "$previous" ] || die "没有 $previous；只能回滚到上一次 --upgrade 之前"
  old_version="$(cat "$WORKDIR/.previous-version" 2>/dev/null || true)"
  do_backup
  install -m 0755 "$previous" /usr/local/bin/dsh-piggy-room-server
  if [ -n "$old_version" ]; then
    VERSION="$old_version"
    write_env
    write_metadata
  fi
  start_binary || die "回滚后启动失败；查看 journalctl -u dsh-piggy-room"
  summary_binary
}

do_restore() {
  local tmp
  [ -f "$RESTORE_FILE" ] || die "找不到备份文件：$RESTORE_FILE"
  tar -tzf "$RESTORE_FILE" >/dev/null 2>&1 || die "备份不是有效的 tar.gz"
  if tar -tzf "$RESTORE_FILE" | grep -Eq '(^/|(^|/)\.\.(/|$))'; then
    die "备份包含绝对路径或 ..；拒绝恢复"
  fi
  log "先备份当前状态"
  do_backup
  tmp="$(mktemp -d "${TMPDIR:-/tmp}/dsh-piggy-restore.XXXXXX")"
  CLEANUP_PATHS+=("$tmp")
  tar -xzf "$RESTORE_FILE" -C "$tmp"
  [ -f "$tmp/manifest.txt" ] || die "备份缺少 manifest.txt"
  local backup_mode
  backup_mode="$(sed -n 's/^mode=//p' "$tmp/manifest.txt" | sed -n '1p')"
  [ "$backup_mode" = "$MODE" ] || die "备份模式是 ${backup_mode:-unknown}，当前是 $MODE；请用对应模式恢复"

  if [ "$MODE" = docker ]; then
    [ -d "$tmp/host" ] || die "备份不是 Docker 布局"
    compose down || warn "停止现有容器失败；继续尝试恢复"
    rm -rf "$WORKDIR/config" "$WORKDIR/secrets"
    cp -a "$tmp/host/config" "$WORKDIR/config"
    cp -a "$tmp/host/secrets" "$WORKDIR/secrets"
    cp -a "$tmp/host/.env" "$WORKDIR/.env"
    chmod 0600 "$WORKDIR/.env"
    compose up -d --remove-orphans
    compose exec -T room sh -c 'find /var/lib/dsh-piggy -mindepth 1 -maxdepth 1 -exec rm -rf {} +'
    docker cp "$tmp/data/." room:/var/lib/dsh-piggy/
    compose exec -T --user 0 room chown -R 10001:10001 /var/lib/dsh-piggy
    # Recreate the whole stack: caddy/authority share room's network namespace,
    # so recreate them together instead of only restarting room.
    compose up -d --force-recreate --remove-orphans
    wait_docker_health || die "恢复后健康检查失败"
    refresh_from_env
    summary_docker
  else
    [ -d "$tmp/etc/dsh-piggy" ] || die "备份不是 binary 布局"
    if [ -d "$tmp/work" ]; then
      for item in .env .install-mode .version; do
        if [ -f "$tmp/work/$item" ]; then
          cp -a "$tmp/work/$item" "$WORKDIR/$item"
        fi
      done
    fi
    refresh_from_env
    systemctl stop dsh-piggy-room.service dsh-piggy-authority.service 2>/dev/null || true
    rm -rf /etc/dsh-piggy
    cp -a "$tmp/etc/dsh-piggy" /etc/dsh-piggy
    install -d -m 0750 -o "$ROOM_USER" -g "$ROOM_USER" /var/lib/dsh-piggy
    find /var/lib/dsh-piggy -mindepth 1 -maxdepth 1 -exec rm -rf {} + 2>/dev/null || true
    cp -a "$tmp/var/dsh-piggy/." /var/lib/dsh-piggy/
    chown -R "$ROOM_USER:$ROOM_USER" /var/lib/dsh-piggy
    chown "root:$ROOM_USER" /etc/dsh-piggy/room.toml 2>/dev/null || true
    chmod 0640 /etc/dsh-piggy/room.toml 2>/dev/null || true
    chown "$ROOM_USER:$ROOM_USER" /etc/dsh-piggy/authority.secret 2>/dev/null || true
    chmod 0600 /etc/dsh-piggy/authority.secret 2>/dev/null || true
    chown "root:$ROOM_USER" /etc/dsh-piggy/authority.env 2>/dev/null || true
    chmod 0600 /etc/dsh-piggy/authority.env 2>/dev/null || true
    start_binary || die "恢复后启动失败"
    refresh_from_env
    summary_binary
  fi
}

do_uninstall() {
  if [ "$MODE" = docker ]; then
    if [ -f "$WORKDIR/.env" ]; then
      compose down
    else
      docker compose -f "$WORKDIR/compose.yaml" down
    fi
    if [ "$PURGE" -eq 1 ]; then
      if [ -f "$WORKDIR/.env" ]; then
        compose down -v
      fi
      case "$WORKDIR" in
        /|/opt|/usr|/etc|/var) die "拒绝删除危险目录：$WORKDIR" ;;
      esac
      rm -rf "$WORKDIR"
      log "已删除容器卷和 $WORKDIR"
    else
      log "容器已停止；配置、secret 和数据卷保留"
      log "彻底删除请执行：sudo $SCRIPT_DIR/install.sh --uninstall --purge --yes"
    fi
  else
    systemctl disable --now dsh-piggy-room.service dsh-piggy-authority.service dsh-piggy-backup.timer 2>/dev/null || true
    rm -f /etc/systemd/system/dsh-piggy-room.service \
          /etc/systemd/system/dsh-piggy-room@.service \
          /etc/systemd/system/dsh-piggy-authority.service \
          /etc/systemd/system/dsh-piggy-backup.service \
          /etc/systemd/system/dsh-piggy-backup.timer
    systemctl daemon-reload
    rm -f /usr/local/bin/dsh-piggy-room-server /usr/local/bin/dsh-piggy-room-server.previous
    if [ "$PURGE" -eq 1 ]; then
      rm -rf /etc/dsh-piggy /var/lib/dsh-piggy "$WORKDIR"
      log "已删除配置、数据和 $WORKDIR；用户/组保留"
    else
      log "服务已移除；/etc/dsh-piggy、/var/lib/dsh-piggy 保留"
    fi
  fi
}

refresh_from_env() {
  [ -f "$WORKDIR/.env" ] || return 0
  DOMAIN="$(sed -n 's/^DSH_PIGGY_DOMAIN=//p' "$WORKDIR/.env" | tail -n 1)"
  IP="$(sed -n 's/^PUBLIC_IP=//p' "$WORKDIR/.env" | tail -n 1)"
  PORT="$(sed -n 's/^ROOM_PORT=//p' "$WORKDIR/.env" | tail -n 1)"
  CODE="$(sed -n 's/^ROOM_CODE=//p' "$WORKDIR/.env" | tail -n 1)"
  VERSION="$(sed -n 's/^ROOM_SERVER_VERSION=//p' "$WORKDIR/.env" | tail -n 1)"
  AUTHORITY="$(sed -n 's/^WITH_AUTHORITY=//p' "$WORKDIR/.env" | tail -n 1)"
  if [ -f "$WORKDIR/.install-mode" ]; then
    MODE="$(cat "$WORKDIR/.install-mode")"
  fi
}

do_status() {
  if [ "$MODE" = docker ]; then
    [ -f "$WORKDIR/.env" ] || die "找不到 $WORKDIR/.env"
    compose ps
    if compose ps -q room >/dev/null 2>&1 && [ -n "$(compose ps -q room 2>/dev/null || true)" ]; then
      compose exec -T room dsh-piggy-room-server admin --socket /run/dsh-piggy/admin.sock status || warn "admin status 失败"
      if [ "$AUTHORITY" -eq 1 ]; then
        if wait_authority_health >/dev/null 2>&1; then
          log "authority: healthy"
        else
          warn "authority: unhealthy"
        fi
      fi
    fi
  else
    systemctl --no-pager --full status dsh-piggy-room.service || true
    if [ "$AUTHORITY" -eq 1 ]; then
      systemctl --no-pager --full status dsh-piggy-authority.service || true
    fi
    /usr/local/bin/dsh-piggy-room-server admin --socket /run/dsh-piggy/admin.sock status 2>/dev/null || warn "admin status 失败（可能需要 root 或 $ADMIN_GROUP 组）"
  fi
}

main() {
  parse_args "$@"
  resolve_workdir
  load_existing
  apply_existing
  case "$ACTION" in
    install|upgrade|rollback|backup) resolve_code ;;
  esac
  validate_args

  local plan_only=0
  if [ "$DRY_RUN" -eq 1 ]; then
    plan_only=1
  fi
  if [ "$YES" -eq 0 ]; then
    case "$ACTION" in
      install|upgrade|rollback|restore|uninstall) plan_only=1 ;;
    esac
  fi
  if [ "$plan_only" -eq 1 ]; then
    print_plan
    printf '[room-base] dry-run 结束；确认后加 --yes\n'
    exit 0
  fi

  case "$ACTION" in
    status) ;;
    *) require_root ;;
  esac
  check_os
  case "$ACTION" in
    install|upgrade|rollback|backup|restore) prepare_common ;;
  esac
  check_disk
  check_ports
  check_dns

  if [ "$MODE" = docker ]; then
    check_docker
  else
    check_binary_tools
  fi

  case "$ACTION" in
    install)
      if [ "$MODE" = docker ]; then do_install_docker; else do_install_binary; fi ;;
    upgrade)
      if [ "$MODE" = docker ]; then do_upgrade_docker; else do_upgrade_binary; fi ;;
    rollback)
      if [ "$MODE" = docker ]; then do_rollback_docker; else do_rollback_binary; fi ;;
    backup)
      do_backup ;;
    restore)
      do_restore ;;
    uninstall)
      do_uninstall ;;
    status)
      do_status ;;
    *)
      die "未知动作：$ACTION" ;;
  esac
}

main "$@"
