# 自建联机底座部署（room-base）

状态：部署层已实现，**未在干净 Ubuntu VM 实测**；Rust/Node 运行时依赖 core 分支的 0.3.0 接口。
基线：`origin/main` `b1eaad5`，分支 `feat/room-base-deploy-20261202`。
设计输入：`work/20261202-room-base/` 的 `DECISIONS.md`、`TARGET-ARCH.md`、`MVP.md`、`SECURITY.md`。

这个目录把“一个 Rust 房间服务器 + 可选 Node 权威 + 可选 Caddy”的部署收成一套自包含文件。目标不是官方托管，而是让房主在自己的 Linux 服务器上：

- 一条 `install.sh` 命令起 Docker Compose 服务；
- 或者用 `--binary` 安装 systemd 服务；
- 客户端填 `域名` 或 `IP:端口` + `PIG-XXXX` 房间码；
- 房主用本地 admin socket 管理玩家；
- 重启后配置/名单保留，房间码不变。

## 1. 拓扑与安全边界

### 1.1 Docker + 域名（推荐公网）

```text
internet :443/:80
  └─ caddy（compose profile https）
       └─ 127.0.0.1:47824（与 room 共享 network namespace）
            ├─ dsh-piggy-room-server（UID 10001，非 root）
            └─ authority 127.0.0.1:47825（与 room 共享 netns）
```

- `caddy`、`authority` 都使用 `network_mode: service:room`，所以它们看到的 `127.0.0.1` 就是 room 的网络命名空间。
- `room` 只监听 `127.0.0.1:47824`；`authority` 只监听 `127.0.0.1:47825`。
- 只有 room 的命名空间发布 80/443；**47824/47825 从不发布到宿主机或公网**。
- Caddy 是唯一入口；room 的 `trusted_proxies = ["127.0.0.1/32"]`，只信这个同命名空间的 Caddy。
- 管理面没有 TCP 端口：`/run/dsh-piggy/admin.sock`，`0660`，组 `dsh-piggy-admin`。
- Compose 给 room 显式 `group_add: ["10002"]`；Docker 覆盖 `user:` 时不保证保留镜像里的补充组，不补就无法创建组可读的 socket。

> 为什么 Caddy 也共享 netns：这样 room 可以真正只监听回环，而不必为了容器网络监听 `0.0.0.0`。代价是 Caddy 的 80/443 端口声明写在 room 服务上（它拥有命名空间），升级/重建时用同一条 compose 命令即可。

### 1.2 Docker + 公网 IP（仅测试）

```text
internet :47824
  └─ room（发布 ${ROOM_PORT}:47824）
       └─ authority 127.0.0.1:47825（共享 netns）
```

- 没有 TLS；房间码、玩家资料明文。
- 必须显式 `--insecure-http`；`room.toml` 同时写 `allow_public=true`、`insecure_http=true`。
- 只建议临时验证/局域网；长期公网请用域名 + Caddy。

### 1.3 裸机 systemd

```text
systemd
  ├─ dsh-piggy-room.service      127.0.0.1:47824（域名模式）或 0.0.0.0:47824（IP 模式）
  └─ dsh-piggy-authority.service 127.0.0.1:47825（可选）
```

- 域名模式：room 只监听回环，Caddy/Nginx 由你安装和配置；`install.sh` 只生成 room/authority 的 unit 和配置。
- IP 模式：room 监听 `0.0.0.0:${PORT}`，同样要显式 `--insecure-http`。
- admin socket 仍然是 `/run/dsh-piggy/admin.sock`；远程管理用 SSH。

### 1.4 永不暴露

| 项 | 规则 |
|---|---|
| authority `47825` | 只回环/共享 netns；compose 不写 `ports`，只共享命名空间 |
| admin socket | 只 Unix socket；不开 TCP、Web、RCON |
| 公网 HTTP | 默认拒绝；`--ip` 必须显式 `--insecure-http` |
| `X-Forwarded-*` | 只信 `trusted_proxies` 内的对端；禁止 `0.0.0.0/0` |
| 管理员 secret | 文件 0600；不写命令行、不进镜像、不进日志 |

## 2. 文件清单

`apps/room-server-rs/deploy/room-base/`：

| 文件 | 用途 |
|---|---|
| `Dockerfile.room` | Rust 多阶段构建；Debian slim；UID 10001；healthcheck |
| `Dockerfile.authority` | Node 22 slim；只复制 authority 两个 mjs + roulette online.js；UID 10001 |
| `compose.yaml` | 基础编排：room + 可选 authority；不发布端口 |
| `compose.ip.yaml` | IP 直连：发布 `${ROOM_BIND}:${ROOM_PORT}:47824`，显式 insecure 环境变量 |
| `compose.https.yaml` | Caddy + 80/443；Caddy 共享 room netns；自动证书 |
| `compose.build.yaml` | 仓库内本地构建镜像（可选，不用于生产安装） |
| `Caddyfile` | HTTPS 反代、HSTS、JSON 日志、X-Forwarded-* |
| `config.example.toml` | 目标 0.3.0 配置示例 |
| `.env.example` | compose 变量示例；`COMPOSE_FILE`/`COMPOSE_PROFILES` 让裸 `docker compose` 可用 |
| `install.sh` | Docker/binary 安装、检查、备份、升级、回滚、恢复、卸载 |
| `entrypoint-room.sh` | 容器入口：检查配置/运行目录，exec `serve --config` |
| `entrypoint-authority.sh` | 从文件读 secret，exec authority 仅回环 |
| `systemd/dsh-piggy-room.service` | 单实例 room；config-based；hardening |
| `systemd/dsh-piggy-room@.service` | 多实例模板；每实例独立端口/配置/socket |
| `systemd/dsh-piggy-authority.service` | authority；仅回环；Node JIT 不启用 `MemoryDenyWriteExecute` |
| `systemd/dsh-piggy-backup.service` | 每日备份 oneshot |
| `systemd/dsh-piggy-backup.timer` | 03:30 UTC，Persistent |

`deploy/` 根目录原有的 `Caddyfile`、`nginx.conf`、`dsh-piggy-room.service` 保持给 0.2.0 预编译包/手工部署使用；新部署请用 `room-base/`。

## 3. 快速开始

前置：

- Ubuntu 24.04 / Debian 12（其他发行版未验证）；
- Docker Engine + Docker Compose v2（Docker 路径），或 Node 20/22 + systemd（binary + authority；Node 要装在系统路径，nvm/home 目录会被 systemd `ProtectHome` 挡住）；
- 一个域名（HTTPS 路径）或公网 IPv4（直连路径）；
- 不要先自动改防火墙；先看脚本打印的端口。

### 3.1 Docker + 域名 + 自动 HTTPS（推荐）

```bash
# 在仓库根目录，或 release 包解压后的 room-base 目录
sudo bash apps/room-server-rs/deploy/room-base/install.sh \
  --domain piggy.example.com \
  --yes
```

脚本会：

1. 检查 Docker/Compose、80/443、DNS（只警告，不改 DNS）；
2. 把部署文件复制到 `/opt/dsh-piggy`；
3. 生成 `config/room.toml`、`.env`、`secrets/authority.secret`、房间码；
4. `docker compose pull && up -d`；
5. 等 room/authority healthy；
6. 打印邀请串、管理命令、需要开放的端口。

完成后：

```text
邀请串: https://piggy.example.com/#PIG-XXXX
```

在云安全组/防火墙放行 80/tcp、443/tcp。**不要**放行 47824/47825。

### 3.2 Docker + 公网 IP（仅测试）

```bash
sudo bash apps/room-server-rs/deploy/room-base/install.sh \
  --ip 203.0.113.8 --port 47824 --insecure-http --yes
```

- 邀请串是 `http://203.0.113.8:47824/#PIG-XXXX`。
- 房间码与资料明文；只建议临时测试。
- 防火墙只需放行所选端口；authority/admin 仍不暴露。

### 3.3 裸机 + 域名（systemd）

```bash
# 用 release 的预编译二进制（默认下载并校验 SHA256SUMS）
sudo bash apps/room-server-rs/deploy/room-base/install.sh \
  --binary --domain piggy.example.com --yes

# 或使用本地已构建的二进制
sudo bash apps/room-server-rs/deploy/room-base/install.sh \
  --binary --domain piggy.example.com \
  --binary-path apps/room-server-rs/target/release/dsh-piggy-room-server \
  --yes
```

脚本会创建 `dsh-piggy`/`dsh-piggy-admin` 组、安装二进制到 `/usr/local/bin`、authority 到 `/opt/dsh-piggy`、配置到 `/etc/dsh-piggy`、unit 到 `/etc/systemd/system`，并 `systemctl enable --now` 启动。它**不会**安装 Caddy/Nginx；域名模式需要你自行把 443 反代到 `127.0.0.1:47824`。可直接用本目录的 `Caddyfile` 作为起点。

### 3.4 裸机 + 公网 IP（systemd）

```bash
sudo bash apps/room-server-rs/deploy/room-base/install.sh \
  --binary --ip 203.0.113.8 --port 47824 --insecure-http --yes
```

room 监听 `0.0.0.0:47824`；authority 仍在 `127.0.0.1:47825`。

### 3.5 不用 install.sh，手工 compose

```bash
cd apps/room-server-rs/deploy/room-base
cp .env.example .env
cp config.example.toml config/room.toml   # 先 mkdir -p config
mkdir -p secrets
openssl rand -hex 32 > secrets/authority.secret
chmod 600 secrets/authority.secret .env
# 编辑 .env / config/room.toml：域名或 IP、房间码、public_url
docker compose pull
docker compose up -d
```

手工方式需要自己处理 UID 10001 的挂载权限（`chown 10001:10001 config/room.toml secrets/authority.secret`）和 health。生产建议用 `install.sh`。

## 4. install.sh 行为

### 4.1 动作与参数

| 参数 | 说明 |
|---|---|
| `--domain <域名>` | Caddy + 自动 HTTPS；只开 80/443 |
| `--ip <IPv4>` | HTTP 直连；必须搭配 `--insecure-http` |
| `--port <端口>` | IP 模式端口，默认 47824；域名模式固定 47824 |
| `--code <4位码>` | 固定房间码；默认保留已有或随机生成 |
| `--no-authority` | 不启动左轮 authority（房间仍可进，左轮不能开局）；binary 模式也不再要求 Node/authority 源码 |
| `--binary` | systemd/二进制模式 |
| `--dir <目录>` | 安装目录，默认 `/opt/dsh-piggy` |
| `--room-version <版本>` | 镜像/二进制版本，默认 `0.3.0` |
| `--build` | 从当前仓库构建镜像（仅 Docker，需在仓库内） |
| `--binary-path <文件>` | 使用本地二进制（仅 binary） |
| `--authority-dir <目录>` | authority.mjs 所在目录（仅 binary） |
| `--insecure-http` | 确认公网 HTTP 风险（IP 模式必需） |
| `--yes` | 真正执行；不加时只打印计划 |
| `--dry-run` | 只打印计划 |
| `--force` | 允许修改已有部署的域名/IP/端口/房间码 |
| `--upgrade` / `--rollback` | 升级 / 回滚 |
| `--backup` / `--restore <文件>` | 备份 / 恢复 |
| `--uninstall [--purge]` | 停服/移除；默认保留数据 |
| `--status` | 查看 compose/systemd 状态和 admin status |

默认 dry-run：任何安装/升级/回滚/恢复/卸载动作不加 `--yes` 只打印计划。`--backup`、`--status` 不需要确认。

### 4.2 检查

- root：只有执行写操作才要求；脚本**不会**自己调用 `sudo`。
- Docker：`docker`、`docker compose` v2、daemon 可用。
- 端口：首次安装检查 80/443（Docker 域名）或所选端口；不 kill 占用进程。
- DNS：域名模式 `getent ahostsv4` 只做提示，不改 DNS。
- 磁盘：`/var` 少于 1 GiB 警告。
- 防火墙：只打印 `ufw allow ...`；不执行，也不碰云安全组。

### 4.3 生成的文件

Docker（`/opt/dsh-piggy`）：

```text
.env                         0600   compose 变量 + 部署元数据
config/room.toml             0640   UID 10001 可读
secrets/authority.secret     0600   UID 10001 可读
compose*.yaml / Caddyfile    0644
install.sh                   0755   systemd 备份单元调用
systemd/                     0644
```

Binary：

```text
/etc/dsh-piggy/room.toml         0640 root:dsh-piggy
/etc/dsh-piggy/authority.secret  0600 dsh-piggy
/etc/dsh-piggy/authority.env     0600 root:dsh-piggy
/var/lib/dsh-piggy/              0750 dsh-piggy
/run/dsh-piggy/                  运行时由 systemd 创建
/opt/dsh-piggy/                  authority 源码 + install.sh + systemd 副本
```

### 4.4 房间码/secret 的幂等

- 已有 `.env` 的 `ROOM_CODE` 会保留；`--code` 改码需要 `--force`。
- 已有 `authority.secret` 会保留；没有 `--new-secret`，避免无意让 authority/room 失配。
- 升级不会重写 `config/room.toml`（保留房主手工修改）；安装/加 `--force` 才重写。
- 模式、域名、IP、端口变化需要 `--force`，避免静默把已有邀请串换掉。

## 5. 配置与环境变量

### 5.1 `room.toml`

以 `config.example.toml` 为准；关键字段：

| 段 | 字段 | Docker 域名 | Docker IP | Binary 域名 | Binary IP |
|---|---|---|---|---|---|
| `server` | `listen` | `127.0.0.1` | `0.0.0.0` | `127.0.0.1` | `0.0.0.0` |
| `server` | `public_url` | `https://域名` | `http://IP:端口` | 同左 | 同左 |
| `server` | `allow_public` | `false` | `true` | `false` | `true` |
| `server` | `insecure_http` | `false` | `true` | `false` | `true` |
| `server` | `trusted_proxies` | `["127.0.0.1/32"]` | `[]` | `["127.0.0.1/32"]` | `[]` |
| `authority` | `url` | `http://127.0.0.1:47825/v1/game` | 同左 | 同左 | 同左 |
| `authority` | `secret_file` | `/run/secrets/authority_secret` | 同左 | `/etc/dsh-piggy/authority.secret` | 同左 |

- 域名模式 room 只监听回环；Caddy 是唯一入口。
- IP 模式是公网明文；`allow_public` 和 `insecure_http` 必须同时为真，否则应启动失败。
- `trusted_proxies` 禁止 `0.0.0.0/0`；Docker+Caddy 只用 `127.0.0.1/32`。
- 名单/审计在 `/var/lib/dsh-piggy`；玩家/对局状态不持久化。

### 5.2 环境变量

设计前缀 `DSH_PIGGY_`，嵌套用 `_`。部署层主要用：

```text
DSH_PIGGY_CONFIG=/etc/dsh-piggy/room.toml
DSH_PIGGY_SERVER_LISTEN=...
DSH_PIGGY_SERVER_PORT=...
DSH_PIGGY_SERVER_PUBLIC_URL=...
DSH_PIGGY_SERVER_ALLOW_PUBLIC=true|false
DSH_PIGGY_SERVER_INSECURE_HTTP=true|false
DSH_PIGGY_ROOM_CODE=...
DSH_PIGGY_AUTHORITY_SECRET_FILE=...
```

- Docker 默认以 `room.toml` 为准；`compose.ip.yaml` 额外设置 `DSH_PIGGY_SERVER_*`，让 IP 模式的明文/公开地址在编排层也显式可见。
- 优先级按设计是 `CLI > 环境变量 > 配置文件 > 默认值`；如果 core 分支实现不同，以 core 为准并在本文件记录。
- 敏感值不放环境变量（`docker inspect` 可见）；用 secret 文件。

## 6. 管理

Docker（在 `/opt/dsh-piggy`）：

```bash
cd /opt/dsh-piggy
docker compose ps
docker compose logs -f room
docker compose exec room dsh-piggy-room-server admin \
  --socket /run/dsh-piggy/admin.sock status
docker compose exec room dsh-piggy-room-server admin \
  --socket /run/dsh-piggy/admin.sock players
docker compose exec room dsh-piggy-room-server admin \
  --socket /run/dsh-piggy/admin.sock kick --player-id <id> --reason "spam"
docker compose exec room dsh-piggy-room-server admin \
  --socket /run/dsh-piggy/admin.sock ban --type machine --value MC-XXXX --reason "grief"
```

Binary：

```bash
sudo dsh-piggy-room-server admin --socket /run/dsh-piggy/admin.sock status
sudo dsh-piggy-room-server admin --socket /run/dsh-piggy/admin.sock players
sudo journalctl -u dsh-piggy-room -f
```

- 管理员是系统账号/组：把用户加入 `dsh-piggy-admin`，重新登录；不要用 root 日常操作。
- admin socket 只在本机；远程管理用 SSH。
- 没有 Web 面板/RCON/公网 TCP admin。
- 白名单/封禁/踢人规则见 `work/20261202-room-base/output/SECURITY.md`；soft 身份（installId/machineCode/pigId）可伪造，白名单是威慑不是强门禁。

## 7. 备份、升级、回滚、卸载

### 7.1 备份

```bash
sudo /opt/dsh-piggy/install.sh --backup
# 或指定目录
sudo /opt/dsh-piggy/install.sh --backup --backup-dir /srv/backups/dsh-piggy
```

- 输出 `/var/backups/dsh-piggy/dsh-piggy-YYYYMMDD-HHMMSS.tar.gz`，0600。
- Docker：包含 `config/`、`secrets/`、`.env`、compose/Caddyfile/install.sh，以及容器 `/var/lib/dsh-piggy`（名单/审计）。
- Binary：包含 `/etc/dsh-piggy` 和 `/var/lib/dsh-piggy`。
- 自动删除 30 天前的同名备份；不做异地备份。
- systemd 的 `dsh-piggy-backup.timer` 每天 03:30 UTC 执行一次。

### 7.2 升级

```bash
sudo /opt/dsh-piggy/install.sh --upgrade --room-version 0.3.1 --yes
```

- 先备份，记录 `.previous-version`，再刷新 `compose*.yaml`/`Caddyfile`/`install.sh`/systemd 单元（保留 `config/room.toml`、secret、`.env`），最后拉新镜像/换二进制并等 health。
- Docker 升级会重建容器，房间内玩家会掉线；提前公告。
- Binary 升级会保留 `/usr/local/bin/dsh-piggy-room-server.previous`。
- 升级失败时 Docker 保留容器日志；按提示执行 `--rollback`。

### 7.3 回滚

```bash
sudo /opt/dsh-piggy/install.sh --rollback --yes
```

- Docker：读取 `.previous-version`，切回上一镜像并等 health。
- Binary：把 `.previous` 二进制换回并重启。
- 回滚前会自动再备份当前状态。

### 7.4 恢复

```bash
sudo /opt/dsh-piggy/install.sh --restore /var/backups/dsh-piggy/dsh-piggy-20261202-120000.tar.gz --yes
```

- 先备份当前状态；校验 tar 不含绝对路径/`..`。
- Docker：停容器 -> 恢复 host 配置/secret/.env -> 起容器 -> 清空数据卷 -> 复制备份数据 -> 重启。
- Binary：停 unit -> 恢复 `/etc`/`/var/lib` -> 修权限 -> 启动。
- 恢复会覆盖当前配置和名单；用 `--yes` 明确确认。

### 7.5 卸载

```bash
# 保留配置、secret、数据卷
sudo /opt/dsh-piggy/install.sh --uninstall --yes

# 连数据卷/安装目录一起删；不可恢复
sudo /opt/dsh-piggy/install.sh --uninstall --purge --yes
```

- 默认不删数据；`--purge` 才删。
- 不改防火墙/DNS；需要自己关端口。
- Binary 默认保留 `/etc/dsh-piggy`、`/var/lib/dsh-piggy`；`--purge` 删除。
- 用户/组不自动删除，避免影响其他实例。

## 8. systemd 多实例（单房 per process）

模板：`dsh-piggy-room@.service`。每个实例：

```text
/etc/dsh-piggy/rooms/<name>.toml
/etc/dsh-piggy/rooms/<name>.env     （可选）
/var/lib/dsh-piggy/<name>/
/run/dsh-piggy/<name>/admin.sock
```

配置里必须写实际路径（systemd 不展开 `%i` 到 toml）：

```toml
[server]
port = 47825   # 示例：每实例不同端口
[admin]
socket = "/run/dsh-piggy/friends/admin.sock"
[moderation]
data_dir = "/var/lib/dsh-piggy/friends"
```

启动：

```bash
sudo systemctl enable --now dsh-piggy-room@friends
sudo systemctl status dsh-piggy-room@friends
```

- 一个进程一个房间；多房 = 多实例/多端口。
- 全局名单建议所有实例读同一份文件，但只允许一个 writer；不要每个实例各写一遍。
- 单端口多房 hub 不在本迭代范围（Phase 2）。

## 9. 安全边界与上线检查

上线前至少确认：

- [ ] 公网只开 443（域名）或明确选择的 HTTP 端口；长期不要开 47824 明文。
- [ ] 外部 `nc -vz <host> 47825` 失败；`docker compose ps` 里 authority 没有 `ports`。
- [ ] admin socket 仅 root/`dsh-piggy-admin` 可访问；`ss -lntp` 没有 admin TCP。
- [ ] `trusted_proxies` 只含反代；直连伪造 `X-Forwarded-For` 不影响 clientIp。
- [ ] `config/room.toml` 与 `secrets/authority.secret` 权限正确；`.env` 0600。
- [ ] 公网 HTTP 启动日志有警告；生产用 HTTPS。
- [ ] 备份/恢复演练一次；知道备份里没有玩家/对局状态。
- [ ] 云安全组和系统防火墙都检查（只改 ufw 不够）。
- [ ] 镜像/二进制来源可校验（GHCR digest 或 release SHA256SUMS）。
- [ ] 已知限制写进公告：soft 身份可绕过、4 位码、无断线重连、无多房、无 Web UI。

### 9.1 已知限制

- **soft 身份**：`machineCode`/`pigId`/`installId` 可伪造/复制；白名单/封禁是威慑。强门禁要等 Ed25519（Phase 1.5）。
- **4 位房间码**：靠限流 + 白名单降低爆破；公开大群不要贴码。
- **无状态**：重启/升级清空玩家与对局；房间码固定但玩家要重新加入。
- **无重连/无多房 hub**：单进程单房间；多房用多实例。
- **authority 内存态**：authority 重启会丢进行中对局；金币仍是客户端账本信任模型。
- **Caddy 共享 netns**：`docker compose ps` 里 80/443 显示在 room 服务上；这是设计，不是把房间端口暴露了。
- **Docker 根文件系统只读**：room/authority 只写 `/var/lib/dsh-piggy`、`/run/dsh-piggy`、`/tmp`；如果 core 增加新的写路径，需要同步 volume/tmpfs。

## 10. 验证与未完成项

本分支已做/未做：

- 已做：`bash -n`、YAML 解析、Compose 语义静态检查、`systemd-analyze verify`（本机限制见 `work/20261202-room-base-deploy/logs/`）。
- 未做：本机没有 Docker，未跑 `docker compose config`/真实 `up`；未在干净 Ubuntu 24.04 VM 安装；未做 Caddy 真实证书、客户端进房、左轮对局、备份恢复演练。
- 必须在干净 VM 补测：
  1. `install.sh --domain ... --yes` 10 分钟内 healthy；`docker compose ps` 全 healthy。
  2. `curl https://域名/` 返回房间服务响应；证书有效；`47824/47825` 外部不可达。
  3. 客户端填域名 + 码进房；Caddy 后 `admin status` 的 clientIp 是真实 IP。
  4. `--ip` 模式起服务，`http://IP:PORT/#PIG-XXXX` 可进；未加 `--insecure-http` 时拒绝。
  5. `--binary` 在干净 Ubuntu 安装、`systemctl status` active、admin status 可用。
  6. 升级 -> health -> rollback；备份 -> restore 后名单/配置保留。
  7. 非 root 容器/只读 rootfs/`cap_drop` 检查；authority 47825 不可达。
  8. 老客户端（不带 identity）在 whitelist=off 时进房不回归。

## 11. 与 core 分支的接口差异

部署层按 `TARGET-ARCH.md` 的目标 0.3.0 接口编写，以下假设必须由 core 分支兑现；如果字段/命令名不同，以 core 为准并回来改 `install.sh`/`config.example.toml`/Docker healthcheck：

| 部署层依赖 | 设计假设 | 当前 `origin/main` 状态 |
|---|---|---|
| `serve --config <toml>` | 0.3.0 子命令 | 0.2.0 只有旧 CLI 参数，没有 `serve` |
| `health --socket <path>` | Docker/systemd health | 未实现 |
| `admin --socket <path> status/players/kick/ban/...` | Unix socket JSONL | 未实现 |
| `[server]`/`[room]`/`[moderation]`/`[admin]`/`[authority]` 字段 | 见 `config.example.toml` | 未实现 |
| `DSH_PIGGY_*` 环境变量 | 优先级 CLI > env > toml | 未实现 |
| `whitelist.json`/`banned-*.json`/`audit.log` | `/var/lib/dsh-piggy` | 未实现 |
| `socket_mode`/`socket_group` | 创建 0660 socket | 未实现 |

如果 core 分支先落地了不同名字（例如 `admin_socket`、`bind`），需要同步：

1. `install.sh` 的 `write_config`；
2. `config.example.toml`；
3. Dockerfile/compose 的 healthcheck；
4. 本 README 的字段表。

## 12. 镜像与发布

- room 镜像：`ghcr.io/clicgger-types/dsh-piggy-room-server:<version>`
- authority 镜像：`ghcr.io/clicgger-types/dsh-piggy-room-authority:<version>`
- `compose.yaml` 用 `${ROOM_SERVER_VERSION:-0.3.0}`；生产建议把 digest 写进 `.env`/compose 或 release manifest。
- 当前只支持 amd64/arm64（与现有 room-server release 一致）；Windows/macOS 服务器不在范围。
- `install.sh --build` 需要仓库源码 + Docker；生产安装默认 `pull`。
- `apps/room-server-rs/scripts/package-release.sh` 仍打包旧的 `deploy/Caddyfile`、`nginx.conf`、`dsh-piggy-room.service`，并额外打包 `deploy/room-base/`、`deploy/README.md` 和 authority 的 3 个 Node 源文件，方便 release bundle 直接 `--binary`。
- 发布前应在 CI 增加 `docker compose config` + compose smoke（room+authority join/admin/ban/kick/restart），本分支未改 CI。

## 13. 故障排查

| 现象 | 检查 |
|---|---|
| Caddy 证书失败 | DNS 是否指向本机；80/443 是否被占用；云安全组是否放行；Caddy 日志 |
| room unhealthy | `docker compose logs room`；是否 core 已实现 `health`/`serve --config`；配置字段是否匹配 |
| authority unhealthy | secret 是否一致；`docker compose logs authority`；47825 是否只回环 |
| 403 Host/Origin | 反代是否保留 Host/X-Forwarded-Host；客户端是否浏览器（Origin 一律拒绝） |
| 封禁/限流看到 127.0.0.1 | Caddy 是否共享 netns/正确设置 XFF；`trusted_proxies` 是否包含对端 |
| 端口被占用 | `ss -lntp`；先停占用服务；脚本不会 kill |
| 权限错误 | Docker 文件 UID 10001；binary 的 `dsh-piggy`/`dsh-piggy-admin` 组；socket 0660 |
| 恢复后启动失败 | 备份是否匹配当前模式（Docker/binary）；`manifest.txt` 的 `mode`/`layout` |

## 14. 一句话

**Docker Compose 是主路径，systemd 是次路径；authority 和 admin 都不暴露，公网只开 443（或显式选择的 HTTP 端口），所有危险动作都要显式确认。**
