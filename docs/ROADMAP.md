# 路线图与待办

## 2026-12-14 0.37.3 桌面迁移提醒与工作事件批量接口

- 本地候选合入 PR #155，收据上限 100,000 条；文件设 48 MiB 上限、存档展开总量仍为 64 MiB，其他 ZIP 单文件维持 8 MiB。容量不足时按 429 拒收，WAL 恢复先预检并保留事务，不截断收据。
- 首次打开旧版面板显示迁移提醒；关闭后不重复，设置入口可重看。提醒提供 piggy latest Releases 与夸克地址；导出旧存档后在新版「设置 → 存档同步」导入，旧版可继续使用，DSH 一键联动保持可用。
- 源码版本已对齐游戏/DSH 0.37.3 与桌面外壳 0.6.9。build、typecheck 与相关 59 项单测通过；双平台 CI、真实 DSH/桌面/Windows 安装器验收及公开发布待维护者完成。npm `latest` 仍为 0.37.0，尚未发布本版本。

## 2026-12-13 桌面端迁移与 DSH 联动

- 新界面与玩法迁至 [piggy](https://github.com/CLICGGER-TYPES/piggy)。本仓库冻结前端与玩法，后续维护 DSH 转发、一键联动、工作事件协议和接口测试。
- README 顶部提供实拍与切换指南。DSH 设置和纸盒页支持直接联动，原生端只收工作事件，旧版 Electron 保留配对与合并。
- Linux 开发构建已用原生 piggy 核对首次连接、事件入账、重启补送与切回，既有存档和未拆盒场景均通过。

## 2026-11-06 六款新猪皮肤接入

- 接入 2026-10-24 审图的六款新猪：邮差、园丁、雨衣、画家、消防员、音乐家；每款 11 个动作，共 66 张 256×256 透明 PNG。
- 解锁：邮差猪完成「快递员」工作、园丁猪完成「园丁」工作后永久解锁；雨衣/画家/消防员/音乐家直接可用。复用现有 `dex.skins` 解锁与选肤流程，不改存档版本、不加新字段。
- 素材：`assets/pigs/skins/skin-<角色>/`；`manifest.json`、`PIG_ART_ASSETS`、`art-revisions`、`PROVENANCE`、`docs/ASSETS.md` 已同步；提示词工作区未保留，来源凭据见 `docs/art-prompts/flat-pigs/six-new-pigs-20261024.md`。
- 测试：新增六款动作图、两项职业解锁、四项直接可用的单元测试；构建/类型检查通过。

## 2026-11-06 macOS 暂停发布

- 用户确认先不维护 macOS，后面有人接手再说。`release.yml` 去掉 macOS 构建，下一版起只发 Windows/Linux；最后一个 macOS 安装包是 `v0.37.2-rc.15`，历史 Release 未删除。
- 保留 `apps/desktop/package.json` 的 mac 构建配置和全部代码；README、发布指南、桌面安装页标注暂停，并写明恢复方式。
- 未改 CI 测试矩阵（本来只有 Ubuntu/Windows），未改旧版本资产。

## 2026-11-05 联机房间：多猪同屏（源码候选，未发布）

- 桌面版主屏新增「联机」App：创建房间 / 输入房间码加入；成功后打开独立的房间窗口（`piggy://room/room.html`，role=room），奶油底、可缩放，最小 520×360。
- 房间只中继外观（名字、等级、阶段、立绘或 emoji）、位置、朝向和 `摸摸/挥手/跳一下`；不共享存档、金币、背包、状态。主机离开即关房。
- 房间码 4 位（去掉 0/O/1/I），显示为 `PIG-XXXX`；UDP 47823 广播发现，防火墙挡住时可粘贴 `piggy://<私有 IPv4>:<端口>#PIG-XXXX`。服务端内存上限 32 只，界面不写死人数。
- IPC 分级：只有面板能建房/加入，只有房间窗口能移动/发表情；关闭房间窗口等同离开。
- 验收：类型检查、构建、13 项房间单测/集成；本机两个真实实例加入、移动同步、2 只和 7 只猪同屏、离开与关房流程。未做真实跨设备 Wi-Fi、Windows 防火墙和公网验收。
- 文件：`apps/desktop/lib/room-*.js`、`apps/desktop/lib/ipc/room.js`、`apps/desktop/renderer/room.*`、`src/client/tabs/room.js`、`docs/design/room-multiplayer.md`。

## 2026-11-05 成就列表浏览（待上游评审）

- 已实现全部／已获得／未获得筛选、跨分类的快达成排序，以及详情返回恢复浏览位置；复用现有徽章与分段按钮。
- 构建、类型检查与成就／图鉴／bundle 相关 17 项测试通过，隔离浏览器交互通过。行为边界见 [设计说明](design/achievement-browser.md)。

## 2026-11-04 菜园帮工精力 / 休息 E1（源码候选，未发布，无 UI）

- 存档 v8：`helper.workers[]` 新增 `shiftAt`（班次锚点）、`resting`（手动休息）、`idle`（没活睡觉）；精力不落盘，由 `(now - shiftAt)` 纯函数算。
- 精力：工作 3h 从 100% 掉到 0、休息 2h 回到 100；**20% 强制休息**，实际工作窗 2.4h / 休息窗 1.6h / 周期 4h。同角色按序号 ×30 分钟错峰，新雇不会一进门就睡。
- 覆盖：只算在岗收菜，`min(已开垦, 4 × 在岗收菜只数)`；休息/暂停释放，其他在岗收菜按工作优先接管，复工回到覆盖池。
- 动作：新增 `setHelperRest { id, resting }`；`setHelperRole` 保留班次锚点，不重置精力。暂停 = 全体休息、精力按时间恢复。
- farm `4.4.0` / classic `3.2.3`；server/client 已 build，candidate registry 与 `store/official-extensions.json` 已按新字节刷新，旧版本保留。E2 才做精力条 / 状态文案 / 地块提示；本刀不改 UI、动画、偷窃防御。

## 2026-11-04 菜园多帮工 Slice 2：帮工页签与多只文案（源码候选，未发布）

- 商店「帮工」页签改为总览 + 列表：帮工 `N/5`、收菜/巡逻只数与总覆盖块数；每只一行（`#id`、角色徽章、覆盖块数、`改收菜/改巡逻`），全局托管开关、帮工仓和页脚原样保留。
- 已雇且未满 5 只时，面板内提供 `helper-additional` 追加雇佣入口（1500/只）；满 5 只不显示，旧 `helper-level` 升级卡片不再渲染。角色按钮用 `data-farm-role` + `data-farm-helper-id` 发 `setHelperRole`，`already` 静默、`unavailable` 轻提示。
- 工具抽屉文案支持多只（`帮工 ×N · 收 X 块`）；全巡逻显示「没有收菜帮工，菜不会自动收」并进入帮工页；单只仍用旧文案。地块说明继续用 `plot.helper && helper.continuous`，不改结算。
- 旧服务端没有 `helper.workers` 时退回原单帮工卡片；经典版 client 不改。只复用现有 `fm-` / `--ac-*`，新增列表与角色按钮样式，纵向堆叠、无新动画。
- farm 仍 `4.3.0`：client 更新为 `f98f3872ba0b452b602e00b0dcad5cc8d764d7fedee97d5a49db3ad5752a218f`，candidate registry、`store/official-extensions.json` 与 bundle SHA 已按新字节刷新；未打包、未上传、未发版。

## 2026-11-04 菜园多帮工 Slice 1：追加雇佣 / 角色 / 排班（源码候选，未发布）

- 雇佣统一 **1500/只**：`hire` 首雇 1 只，`hireAdditional` 追加到最多 5 只；`HELPER_PRICES = { hire: 1500, additional: 1500, level: [0, 2000, 6000] }`，`level` 只为旧导出形状保留。旧 `helper-level` 升级仍返回 `unavailable` 且不扣钱。
- 新动作 `setHelperRole { id, role }`（只认 harvest/patrol，成功即 `locked=true`）和 `setHelperSchedule { mode }`（auto/manual，只影响以后雇佣，不清已有 `locked`）。
- 新雇默认角色：自动排班且收菜覆盖已铺满已开垦地 → 巡逻，否则收菜；手动排班一律收菜。
- 商店按状态产出 `helper-hire` / `helper-additional`（1500/只），满 5 只不产出帮工条目，不再产出 `helper-level`。
- 全巡逻期间结算把 `lastAt` 推进到当前，`harvest → patrol → harvest` 不追溯收获/补种；覆盖仍按收菜只数连续分片。
- 服务端新增导出 `HELPER_MAX`、`HELPER_PLOTS_PER_WORKER`；farm 仍 `4.3.0`、经典版 `3.2.2`，candidate registry 与 `store/official-extensions.json` 的哈希已按新 server 字节刷新。没有 UI/动画/精力/偷窃，未打包、未上传、未发版。

## 2026-11-04 菜园多帮工 Slice 0：v7 数据模型（历史）

- 只做数据模型：`FARM_DATA_VERSION` 6 → 7，`helper.workers[]`（1–5 只，`role` 收菜/巡逻）与 `helper.schedule` 落档；旧字段全部保留。
- 旧档按 level 0/1/2 补 1/2/4 只收菜帮工，覆盖仍是 4/8/16 块；巡逻不占地。迁移不结算、不补 XP。
- 覆盖改为「4 × 收菜帮工只数」；合并按数量取 max（≤5）、角色取结算更晚一侧、`locked` 取 OR、帮工仓相加。
- `view.helper` 新增 `count/max/canHire/hirePrice/schedule/workers[]`，旧字段不变；经典版只用旧字段，无需改 client。
- 没有新动作、商店条目、UI、精力、偷窃或动画。`extensions/farm/client.js` 字节未变（client SHA 仍为 `b2a1aa42…`）。
- 旧「管地数」升级（helper-level）条目当时保留，但购买返回 `unavailable` 且不扣钱——`level` 已不影响覆盖，先堵住花钱买空升级；Slice 1 已把它换成 1500/只的追加雇佣（见上节）。
- 版本/哈希仅为源码候选同步：farm `4.3.0`、经典版 `3.2.2`，已写入 candidate registry 与 `store/official-extensions.json`；公开 4.2.1 / Gitee 4.2.0 身份不变，未上传、未打包、未发版。附录：Slice 1 才做追加雇佣/改角色/排班动作与商店，Slice 3 才发版。

## 2026-11-01 成就第二期（PR38 已合入）

- 新增六项成就，复用鱼类/纪念品图鉴、鱼获累计、菜园收获事件和矿洞最高层数；最多展示 34 项。具体条件、兼容边界及隔离试玩见 [设计说明](design/achievements-phase-two.md)。
- PR38 原贡献提交与作者历史已保留并合入 main；双平台 CI 通过。游戏及扩展版本不变，没有创建发行或发布 npm。六张徽章按用户指定的现有正常小猪画法制作，仅改主题配色与身旁道具。

## 2026-11-01 RC6 菜园目录渠道状态（当时记录）

- RC6 游戏0.37.2-rc.6 / 桌面外壳0.6.8-rc.4 已发布。菜园4.2.1扩展包已独立发布，GitHub bundle SHA-256 为 `bde53852c08f3cb28d5a7155a6efa30988336df2f80be6f96c41fecea86d7fa0`，minGame 为0.37.2。
- GitHub公开farm目录条目为4.2.1，Gitee公开目录保持4.2.0；本次不发布Gitee目录更新。
- GitHub目录严格检查覆盖各渠道逐文件官方SHA、渠道下载URL及同版本双渠道元数据一致性。RC6真实AppImage刷新/更新界面复验仍待完成，不记录为已通过。
- 当前RC6只接入云存档配置与只读连接测试；云存档上传、恢复与冲突处理均暂缓、尚未实现。多猪正式入口和稳定ID仍未实现。

## 2026-11-03 MULTIPIGUI01 本机多猪与 owner 云同步服务候选（未合并，未做 UI）

- 基于已合并 main `dcc211e17a3d35d30618898fd884225a83bcc0c5`。OwnerDocument runtime 增加 roster、安全新增纸盒猪和持久目标选择服务；新增/切换复用现有 owner 写事务、设备选择记录与保存后重启。默认 v15 与 DSH 固定 `pigId` 启动未改变；当前候选按一个选中目标重启显示，没有做并发多只窗口，用户的并行展示需求仍开放。
- owner 云同步新增面板 API：显式 `local-to-cloud` 只发布到空分支或确认同内容，发现不同远端历史就拒绝；`cloud-to-local` 读取完整 owner ZIP 并进入现有预览/新根/切换流程，不覆盖当前 owner。默认仍关闭；成功首同步后才绑定本机 owner 与 remote/branch，启用现有 Git 队列定时推送和历史读取。它不使用旧 flat v15 ZIP。没有接 owner 云历史恢复覆盖或 DSH 云运行路径；云 API 尚无页面按钮，也没有真实 GitHub/Gitee 连接验收。
- 本机 focused 契约 19/19、TypeScript typecheck exit 0、`git diff --check` 通过；完整 CI 待 PR。服务层和 local bare Git 测试不等于真实产品 UI、跨设备或在线同步已通过。
- 多猪/云/帮工原型在独立 `UI_PROTO_OWNER_ARCHIVE01-PI-01`：左侧展示共享 owner 资源/每猪身份和云同步方向，右侧已更正为菜园帮工在菜园场景中的工作/巡逻/休息；规则草案注明休息时作物自然生长、暂停不追补、恢复沿用现有周期。动画/节奏仍需用户确认；本候选没有改帮工玩法、75% 经验或任何 UI。
- 仍未实现：LAN/公网客户端传输与认证/会话权限、多猪并行窗口、跨设备目标显示与重连、owner 云 API 的 UI、DSH owner 云接线、帮工新动画；owner IDs 仍只是数据身份而非授权。

## 2026-11-03 LANTRANSPORT01 私有 LAN 会话服务（独立候选，未合并）

- 在 PR58 OwnerDocument 会话基线上增加显式面板 API 与真实 HTTP listener；默认不启动并绑定 loopback，只有面板明确启动后才监听。配置地址只接受具体 RFC1918/link-local 私有 IPv4，拒绝通配与公网地址。60 秒一次性邀请绑定服务端 roster 中的一只猪，配对后的 bearer token固定到该目标 session；状态、命令和动作请求不能自行指定 owner/pig。
- 协议限制请求体/头部，拒绝 `Origin`，对命令/动作做白名单校验；每个会话使用有序序号和 requestId 回执，连接中断后可查询当前序号并重放相同请求。服务关闭会处置 listener/session/临时令牌，服务进程重启后需重新配对。LAN HTTP 未加密，只用于可信私有网络，不能用于公网部署。
- focused Node socket/manager 契约覆盖两个真实 loopback HTTP 客户端、同一 owner 下不同猪本体隔离与共享金币、同序号并发写保护、一次性配对、配对响应丢失恢复、动作响应丢失后的幂等重试；另有 typecheck。此为本机真实 socket 合同，不是跨设备网络、产品 UI 或真实局域网验收。单 listener 不能接入另一台设备自己的 owner 档。尚无邀请/连接界面、自动发现、持久设备身份、跨进程回执、TLS/公网服务、房间或多猪并行窗口；DSH 外部控制器也未接入此服务。

## 2026-11-03 DSHLANPUBLIC01 DSH OwnerDocument 接线与 TLS 候选（本地验证，未合并）

- DSH 的显式 OwnerDocument opt-in 新增仅限 loopback 的 `/dsh-piggy/owner/*` 控制路由。路由按每次请求创建并处置 pig session；可列出/新增同一 OwnerDocument 的猪，并对明确 `pigId` 查询状态、执行现有命令/动作，不设置进程级 active pig。默认 v15 DSH 入口及原命令/路由不变；这不是多猪 UI，也不是多 owner 合并。
- DSH owner 网络保持默认关闭，需显式插件配置 `ownerNetwork.enabled=true` 后再由 loopback POST 启动。邀请仍由既有一次性配对协议发放，绑定同一 OwnerDocument 中的单只猪。TLS 证书/密钥从 owner 文档旁私有 `.network` 目录读取；只有证书密钥有效时才允许绑定一个具体公网 IPv4，拒绝通配地址。证书与握手只在 127.0.0.1 测试，没有部署或实际监听公网。
- DSH `ownerCloud` 默认关闭；显式 `local-to-cloud` 首次同步复用完整 OwnerDocument ZIP、既有 Git 队列和远端 CAS 基线。本机 readiness marker 放在 DSH_HOME 并按 owner/remote/branch 匹配。`cloud-to-local` 已接安全恢复路径：远端完整档先预览，确认后由既有导入事务在 DSH_HOME 的独立根建立副本，选择记录 pending/active，只有副本回读并成功打开才切换；失败回退原选择并保留新副本。桌面端既有 owner 完整档导入仍保留。
- 定向本机 Node 覆盖 DSH 多目标请求会话、owner 共享金币/独立猪名、loopback HTTPS 配对、云 readiness 重开以及云端恢复副本的导入/切换/回滚；只在本机临时 owner 档和 TLS 测试证书上运行，不是 DSH 实机/跨设备 UI 或公网验收。仍未实现：DSH 云设置与恢复 UI、外部设备的信任配置 UI、不同 owner 各带一猪进入同一世界、公网部署/房间与多猪并行展示。

## 2026-11-03 M2 OwnerFlow（显式 opt-in 隔离候选，未合并/未做 UI 验收）

- 在 D01 OwnerDocument 纯 codec、D02 文件事务/迁移库之后，当前隔离候选把两者接到 `createGameRuntime`、DSH adapter 与桌面 host。只有调用者显式提供 `ownerDocumentPath`、`pigId` 和初始化所需的 `legacyStatePath`/`ownerId` 才进入此路径；默认 DSH/Desktop 路径仍各自使用原 v15 单猪存档，不自动共享或合并。
- owner 文档用调用者提供的稳定 `ownerId` 与 `pigId` 保存一份共享资源和多个猪 body。现有单猪命令、`/state`、`/act` 适配到绑定的 session；owner 内金币、背包、菜园等共享，猪名字/成长等 body 分开。`reset`/`adopt` 只替换当前猪 body。ID 只标识数据，不能作为授权。
- 创建 owner 文档时只读取明确指定的旧 v15 文件，保留源字节不变；目标文件的迁移/写入使用 D02 事务与 revision CAS。并发进程可打开同一目标，但旧 revision 的写入会被拒绝，当前候选不提供实时跨进程同步。owner 模式拒绝 flat archive 与 cloud 操作；云存档上传、恢复、冲突处理继续暂缓。
- 当前隔离分支针对 owner/runtime/store、旧兼容路径和 DSH/Desktop 接线的定向 Node 契约为 131/131；变更生产 JS 的 TypeScript 5.9.3 定向检查与语法检查通过。PR50 双平台 CI `41566650671`、文档状态后续 CI `41567617112` 均通过。owner-document Desktop 模式暂不运行只识别 flat v15 的安装器选择导入，待 extension target/context 接线。私有 Electron 45.2.1 AppImage（source `a498c894`）已构建并静态回读：143,045,231 bytes，SHA-256 `aaf9d2c36eddbb42a8ef81362342449a52710de01dcb6bbc44c36b4b1be70d96`，379 个 game payload 文件逐字节一致；应用未执行，独立真实桌面/DSH UI 验收仍待完成，不把 Node/静态回读记为端到端产品验收。

## 2026-11-03 ARCHIVEOWN01 存档服务边界（显式 API 候选，未接生产入口）

- 新 `runtime/owner-document-archive.js` 提供显式 owner document ZIP 导出、只读预检、确认后导入与恢复 API；旧 flat v15 只在调用者指定 ownerId/pigId 后映射为单猪 owner document。导入仅创建全新 owner 根目录，已有目标一律拒绝，不猜测跨 owner 合并或覆盖策略；目录发布沿用 D02 文件事务与同文件系统原子 rename。
- owner ZIP 记录完整 owner document、通过现有校验的皮肤/官方扩展 sidecars 与 work receipts。损坏身份/引用/收据、pending work WAL、未支持资源或不完整证据会拒绝或要求明确接受现有 warning；localStorage、设备偏好与 cloud settings 不打包或写回。旧 v15 源字节保持不变。
- ARCHIVEOWN01 当时只交付 archive/service contract，尚未接入桌面设置或导入界面。ARCHIVEUI01 在此基础上增加桌面主进程入口与独立设备选择；候选动态验收状态见下一节，不能把服务层契约误记为已通过 UI。

## 2026-11-03 ARCHIVEUI01 完整存档桌面入口（候选，等待独立 UI 验收）

- 设置页保留现有“当前小猪存档”flat v15入口；进入 OwnerDocument 模式后为保护共享资源，旧单猪导入/导出控件停用且说明原因，flat 导入仍由宿主拒绝。完整档入口只在活动游戏运行时导出 owner-archive capability 时显示，DSH/stage/旧缓存游戏包不会显示或接收 OwnerDocument 路径。
- 默认 legacy v15 完整档导出只在内存映射为单猪 owner 文档，原 `state.json` 字节不改、也不自动迁移。完整档 ZIP 预览显示各猪成长摘要及共享金币、背包、菜园；设备 localStorage/显示/声音偏好不打包。导入只创建新的本机 owner 根目录，拒绝已有目录；旧 owner、原 v15 与兄弟猪不会覆盖或合并。
- 用户批准“导入并切换”：完整事务回读成功后先保存并停止旧宿主，再写独立 `owner-archive-selection.json` pending 选择并重启。新运行时 capability、OwnerDocument、目标猪与窗口启动成功后提交 active；启动失败回滚原选择、保留已导入副本。该流程不实现 owner 选择器、跨 owner 合并、联网或云上传。
- ARCHIVEUI01 开发候选的定向 source tests/typecheck/build 已通过；CI与独立桌面 UI尚待完成。Node/契约检查不记为产品 UI 验收。

## 2026-11-03 RESOURCEFLOW01 展示资源上下文接线（隔离候选，未做 UI）

- 基于 M2 `a498c8941e1fd7485d4c6f7e95ad5cc3e86534e6`。`PresentationContext` 可选接收不可变 `ownerId`/`pigId` 标签，并公开它实际采用的 art registry；`mountGame` 把同一 identity 和 registry 交给展示上下文与动作 player。缺省 identity 继续为 null、默认 art registry 与旧单猪挂载不变。IDs 只是数据标签，不是认证或授权。
- 同一 owner 的展示可按调用方提供共享 art/action registry 引用；各自 state provider、DOM/action player 与 audio channel 仍按 presentation 隔离。`customSkins`、skin/worn 归属表、skin pack 文件路径不变；声音配方仍为现有静态表，AudioContext/音量仍为设备级。
- 无头 Node 契约 58/58 通过，完整 typecheck exit 0；现有构建刷新根 `client.js`（SHA-256 `67f4bde8a073ce4e261f40e7753e6a08c684ec6bb27273eefe95b2b318644715`），farm client/server 生成物未变。PR CI 与独立 UI 尚待完成；没有新 skin/audio pack、selector、玩法或数据格式。

## 2026-11-03 ADAPTEROWN01 owner 身份进入展示上下文（隔离候选）

- DSH 和 Desktop owner 路径继续共用同一 `OwnerDocumentRuntime`。owner `/state` 响应只在 headers 标出该 route 所绑定 session 的 `ownerId`/`pigId`；客户端 presentation 首次收到后绑定一次，后续响应不能把实例改绑到另一只猪。身份只是数据标签，不选目标、不授权；默认 v15 状态体与响应 headers 不变。
- `createArtContext` 在没有调用方专属资源表时仍选现有只读 `defaultArtResources`，且已提供给动作 player。当前 host 没有 owner 专属 resource-registry 载入/传输入口，这批不复制 registry、不新造 asset 协议；owner skin sidecar 继续走现有共享文件路径。
- 这是来源码级 adapter 接线；没有增加 UI/目标选择器、存档字段或网络功能。独立桌面/DSH UI 验收尚未覆盖。

## 2026-11-02 主线集成与实际覆盖（PR36、PR42 协议改动、PR43）

- [PR36](https://github.com/CLICGGER-TYPES/dsh-piggy/pull/36) 存储模块拆分已合入 main：保留 v15 数据格式、legacy 四个出口、60 项 API 名称/顺序、live getter 与保存/回滚时序；相关 45 项测试、TypeScript 5.9.3 类型检查与构建通过。未声称该项有新增原生 UI 覆盖。
- PR42 的 `piggy://` 协议路由抽离已随 PR43 集成进入 main，当前模块为 `apps/desktop/lib/game-protocol.js`。双平台 CI 均为 2,425 项，Linux 2,413 通过/12 跳过、Windows 2,420 通过/5 跳过，零失败。c566 候选的隔离 Linux VM 有限真实 UI 覆盖包括孵化、面板、菜园、商店、工具和种子流程；Windows 记录来自较早的 0f1884c 候选，不能算作 c566 的 Windows UI 验收。
- [PR43](https://github.com/CLICGGER-TYPES/dsh-piggy/pull/43) QA 操作库已合入 main；CI 中 Linux 标准库契约 9/9 通过，15 个 Python 源文件 AST 检查通过。独立执行者用 r6 原型通过真实 native input 点击 DSH Continue，Notice 消失并进入下一页。键入、滚轮、拖拽和桌面 hatch 未在该次 UI 中验证；此项不代表完整 DSH/OpenCode 或 Windows 原生 UI 验收。
- 当前 main 尚未把窗口与启动编排整体移出 `main.js`；面板与猪窗口句柄分别由 `panel-window.js`、`pet-window.js` 单一持有，装配与几何/交互算法仍在组合根。
- 2026-11-04 ARCH01 已把面板控制、全屏、桌面服务、猪 roster、显示器监听、owner 运行时探测等拆到 `apps/desktop/lib/`，`main.js` 从 2241 行降到 1490 行；启动 `whenReady` 编排仍留在组合根，下一刀是窗口管理。

## 2026-11-02 MAIN02 主进程退出生命周期拆分（PR44 已合入）

- 基线为已合并 PR43 的 `b5dedefb68b50b41ceb4f696730f65398f67f2b2`。`desktop-lifecycle.js` 统一持有关闭状态与动作预约，保留存档保存、失败重试、退出等待与外壳安装时保留 `shellUpdates` 的顺序；`main.js` 继续装配运行时资源，窗口与启动编排仍留在组合根。
- PR44 已合入 main，CI 双平台成功。开发侧相关 Node 契约 29/29 通过；完整本机类型检查因隔离 checkout 缺 Electron 相关依赖未完成，使用 CI 验证。
- QDESKFINAL01 exit-final03 对 PKG09 完成一次核心 Linux 正常退出与同 profile 冷重开验收：真实 Exit 点击后约 1.26 秒进程组为空、CDP 不可达、runtime lock 释放；冷重开后 `hatched=true` 且 coins 仍为 500。附加的第二次 Exit 因截图文件 `O_EXCL` 重名未点击，记为 NOCOVER；runner exit 1 只反映这项可选覆盖未完成，不否定前述一次正常退出与冷重开结果，也不代表长期稳定性。

## 2026-11-03 HOSTOWN01 启动运行时句柄所有权拆分（隔离候选）

- 基线为 main `5d8c786fe4dea6042e23175570cb315378893e0a`。新 `apps/desktop/lib/desktop-runtime.js` 唯一持有后台 host、版本服务及两个启动 Promise；`main.js` 仍保留迁移、代理/更新器、版本、首次游戏下载、host、协议、窗口与托盘的原顺序，只通过 live getter 获取句柄。
- 定向 Node 契约 6/6 通过，覆盖 pending 立即可见、host/versions 启动拒绝传播、退出等待两项启动后再读 live host 并关闭版本服务；相关 JS syntax checks 通过。隔离 checkout 没有 TypeScript 编译器，本地完整 typecheck 未运行，由 PR CI 验证。无产品 UI、VM、打包验收。

## 2026-11-02 WINOWN01 面板窗口所有权拆分（PR45 已合入）

- 基线为 main `4abcac24dcbba6c12236fd59cddd2ba71d38f125`。`apps/desktop/lib/panel-window.js` 单独持有面板 `BrowserWindow`、renderer 就绪态及创建/renderer 退出/销毁生命周期；`main.js` 通过 live getter 访问句柄。面板开关、几何、菜单、焦点和 hit/shape 算法保留在原组合根，pet 拖动/飞行不变。
- 最终提交 `536f1657777b2a264df268d42da15fc753a18dc0` 已合入 main；`102cc73cd42ab3ff3b2739fafcb7fd4b4c2d523c` 的猪窗口所有权也已合入，当前 main 为 `5d8c786fe4dea6042e23175570cb315378893e0a`。主线 CI `41475536965` 成功。

## 2026-11-02 PETOWN01 猪窗口所有权拆分（PR46 已合入）

- 基于 WINOWN01 最终提交 `536f1657777b2a264df268d42da15fc753a18dc0`，`apps/desktop/lib/pet-window.js` 唯一持有猪 `BrowserWindow` 句柄，并转发 ready、加载失败、renderer 退出与关闭事件；旧窗口迟到事件不能污染当前句柄。`main.js` 用 live getter 装配窗口；显示门、位置、drag、flight 与 shape 算法不变。
- 定向桌面窗口/输入及生命周期测试 132/132 通过，覆盖新旧窗口替换、Linux 显示重建、show gate、IPC 所有权与拖动/shape 路径。PKG10 Linux 定向 UI 覆盖孵化和面板开关；DRAGSETTLE02 真实拖动记录 drag start/end/ticks、mouseup 已释放，等待同一 owned 窗口及猪位置连续稳定约 590ms 后真实右击重开面板，`data-open=true` 并可见。该有限流程不代表完整 flight 视觉、长期稳定或 Windows/macOS 原生 UI 验收。

## 2026-11-02 Electron 45.2.1 Linux X11 候选（CI、私有包及有限原生 UI 已验证）

- PR41 源码候选 `a7ce5727a3842fa7a834a1767aab773c2ebb64fa` 基于 `5b7823ef8d941ebee96b07f91bb2170730921b07`，只更新桌面运行时声明和锁文件。Electron 45.2.1 使用 Chromium 156.0.8078.75；主进程输入算法、游戏数据、schema 与产品 UI 没有因运行时切换而改动。运行时源码已随后续协议/QA 整合进入当前 main。
- [PR41 CI](https://github.com/CLICGGER-TYPES/dsh-piggy/actions/runs/41380319515) 双平台通过：Linux 2407/2419 项通过、0 失败、12 跳过；Windows 2414/2419 项通过、0 失败、5 跳过；构建、类型检查与生成物 freshness 均通过。
- 私有 PKG06 AppImage 已构建并完成静态回读，大小 143,020,760 bytes，SHA-256 `1a09b9ca0db95b9a9e0e94b24023c39ab0b6823167497c8027d08fe63846573f`。72 个 Electron 45.2.1 官方 ZIP 成员、桌面 ASAR 配置源和 375 个游戏文件均按记录做了字节核对。该私有包曾在隔离 Linux VM 中用于 R05/R06/R08 原生 UI 验收，未公开发布。
- R05 观察到真实宠物点击使 `data-poke=1`；OS 指针与 Electron 屏幕坐标已记录；90.01 秒内 46 个样本显示进程组和 CDP 均存活，观察窗口内未见 GPU fatal，但原始 stderr 在窗口结束后的清理阶段记录到 fatal（03:26:58.494Z）。这不等于关闭过程无 fatal 或长期稳定。R06 通过三次真实点击孵化，并完成右键开面板、导航、设置页滚动和普通开关操作；DOM `data`/`aria` 与本机 `localStorage` 读回相符。孵化前后截图和 `data-unhatched=false` 已记录，视觉收起按真实界面接受；原生 hidden-state 检查仍为 NOCOVER。
- R08 的 C7 步骤全部 exit 0：真实孵化、面板操作以及 farm 4.2.2 菜园、商店、工具与种子页面操作通过；实际加载的 farm client SHA-256 为 `b2a1aa42732ade32108a74b9e8c6286297154f37261e553952f59dd87dd41200`。受限空白点的 X11 press/release 各一次、renderer 未收到 trusted 输入通过；此结果不代表像素级点击穿透精度。R08 原始收据 `farmUi.reason` 留有旧 fallback 字符串，状态与逐项证据均为 PASS；未修改原始日志或重测。
- 本轮完成桌面 renderer controller D 与 farm client E 源码拆分及有限 Linux 默认流程代表 UI；尚未覆盖设置持久化重开、Windows/macOS、DSH/OpenCode、完整 flight 视觉、主进程完整拆分、稳定猪 ID 或在线多猪。R05 的 90 秒观察不等于长期稳定性结论。历史 R33F 曾在同一 Electron 45.2.1 候选中出现 GPU process fatal，根因未定位；不能宣称已修复。
- GitHub 公开 RC6 与 farm 4.2.1 tag、bundle、registry 和旧 hash 保持不变；Gitee 不更新，4.2.2 候选未公开。云存档上传、恢复与冲突处理继续暂缓。

## 2026-11-02 MAIN01 主进程协议边界拆分（已进入 main，有限 Linux UI 已验证）

- 已将 `piggy://` 静态资源与 `/dsh-piggy/…` 请求转发抽到 `apps/desktop/lib/game-protocol.js`。基于 `0f1884c9f5728c5258d10dd237705b81347bf02c` 的源码候选为 `c566873432023171e9951d8f3c0f8624fc51318a`，协议改动随 PR43 集成进入 main。`main.js` 保留 scheme 权限声明、原注册时序与 `registerProtocol(gameDir)` 薄装配；新模块保留 live host/closing getter 和原有状态通知回调。
- [PR42 CI](https://github.com/CLICGGER-TYPES/dsh-piggy/actions/runs/41392852728) 双平台全绿：Linux 2,425 项（2,413 通过、12 跳过、0 失败）；Windows 2,425 项（2,420 通过、5 跳过、0 失败）。
- 独立 Linux 真实 UI 对该 c566 候选完成有限代表流程：私有 Electron 45.2.1 AppImage 为 143,020,279 bytes / SHA-256 `332c2b4cfeb58a8dd3d60845bfa0ed958ce9126af226a8c417146ded498de506`；10 次真实 XTest 输入、孵化、面板及 farm 菜园/商店/工具/种子页面操作通过；实际加载的 farm client SHA-256 为 `b2a1aa42732ade32108a74b9e8c6286297154f37261e553952f59dd87dd41200`。源码、私有包、raw 日志与截图已独立审阅；这不代表完整交互或跨平台原生验收。
- 该 Linux 轮次的 Chromium GPU fatal 首次出现在 05:32:19.794Z，晚于 UI batch 完成（05:32:19.701Z）和 xev 清理（05:32:19.748Z），早于 AppImage 清理（05:32:24.947Z）。旧 a7 候选 R05/R08 raw stderr 也记录到同类 fatal；缺少精确 SIGTERM 发送时点，因此不能判为协议拆分回归，也不能宣称清理诱发、GPU 已修复或长期稳定。原始日志保留。
- Windows 有限代表 UI 使用的是 PKG07W 的 `0f1884c` 候选，不是 c566：已观察实际启动、4 次点击孵化、面板、设置和扩展页面；随后真实点击 page2 的 `Exit` tile，浮动宠物与面板视觉消失并返回桌面。未枚举进程或存档锁，也未验证重开持久化。farm 的 UI 安装入口、完整 NSIS 安装/卸载、macOS、DSH 和 OpenCode 尚未覆盖。
- 整体桌面架构仍未完成：主进程窗口与启动编排、稳定猪 ID、本机多猪持久化及 LAN/公网网络未实现。云存档上传、恢复与冲突处理继续按用户要求暂缓；Gitee 不发布。公开 RC6/farm 4.2.1 不变，farm 4.2.2 独立候选包未公开。

## 2026-11-02 EXITTRACE01 与 DSHCUR01 补充证据（诊断/包检查，不代表验收完成）

- EXITTRACE01 使用 MAIN01 源码 `c566873432023171e9951d8f3c0f8624fc51318a` 与私有 Linux AppImage（143,020,279 bytes，SHA-256 `332c2b4cfeb58a8dd3d60845bfa0ed958ce9126af226a8c417146ded498de506`）。A 完成三次孵化并真实右键，但面板在首次 readback 中未显示，日志没有 `panel shown`/`panel closed`；正常 Exit 未到达，结果为 NOCOVER。此次证据不能确认面板未显示的原因，也不能归因于 blur 链。
- B 执行一次冻结的 stop 控制；SIGTERM 的 Python audit 记录为 07:44:30.835/.840 的调用前 attempt，随后在 07:44:30.875107 记录 Chromium GPU fatal。audit attempt 不证明内核已投递信号，也不能单独证明其触发 fatal。A 清理阶段同类 fatal 日志也只出现在审计 TERM attempt 之后；正常 Exit 路径和长期 GPU 稳定性仍未验证，原始证据保留。
- DSHCUR01 私有 npm 包为 7,045,671 bytes，SHA-256 `1bad7e2b6685442a2e2bf0078cd0f1878b0e91f33a953680fe8b089fa569c8af`；608 个包内文件与当前 MAIN01 源码逐字节相符。这只是静态打包检查，未做当前候选的真实 DSH/OpenCode 运行验收。当前 `PATH` 查找未找到 Chromium，但不足以判断系统未安装；`/snap/bin/chromium` 尚待 QA 核查。

## 2026-11-01 存储模块拆分（PR36 已合入）

- MODSPLIT02-B/C/A 源码拆分已完成：legacy-state 兼容入口仍只导出原四个符号；owner-resources 继续唯一持有 canonical resources、同步事务与 rollback，owner-targets 仅管理 target holder/facade 生命周期；store/api.js 保持原 API 属性顺序、live getter 与方法签名，命令实现按职责分组。相关 focused tests 45/45 通过，typecheck 与 build 通过；未重跑完整套件或产品 UI。MODSPLIT02-D/E 是 2026-11-01 对存储拆分子项的暂缓记录；2026-11-02 renderer D 与 farm client E 源码及有限 Linux UI 状态见上文。farm 4.2.1 公开附件保持不变。

## 2026-11-02 桌面 renderer controller 拆分（候选，有限 Linux 原生验收完成）

- MODD01 从本地基线 `91ef248ed273db72a5dc7f34de434d5088422528` 拆出兼容门面、pet/layout/input controllers；desktop `version=6`、pet/panel/ext 路由、旧壳降级、shape/hitShape、拖动/飞行几何顺序保留。生成 `client.js` 已更新，SHA-256 `ec893dcdbfae081147b4da9f76016ea24e9bbbdf14127eedffb170c1041e006d`。
- 开发侧受限验证：RC6 离线 esbuild 构建完成；controller/drag/hit focused 最终 15/15，bundle 与 convention 守卫 9/9，最后 bundle freshness 2/2，TypeScript 5.9.3 typecheck exit 0。R05/R06/R08 的 Linux 原生代表流程已按顶部状态记录；完整桌面交互与跨平台验收仍未完成；该候选后续整合状态见顶部。
- 范围仍限于 renderer controller 拆分。随后 `game-protocol.js` 与 `desktop-lifecycle.js` 已把协议和退出生命周期移出 `main.js`；窗口/启动编排仍留在组合根。farm client 源模块化 E 已在下方集成。真实多猪入口/稳定 IDs、按猪独立存档及实际联网也都未实现；整体架构仍未完成。

## 2026-11-02 Farm client 源码模块化（隔离候选，CI 与有限 Linux UI 已验证）

- 从 `9cf4c544acfe23a2441f212536c821900f90e4fa` 开始，把公开客户端的单一临时状态工厂、DOM/素材宿主工具、动作与焦点、菜地视图和商店/背包视图分到 `src/extensions/farm/client/`。入口仍创建一个 client instance 并注册一次 farm render；`manifest.json` / `server.js` / `client.js` + assets 下载协议、宿主接口与现有 UI/动作语义不变。
- `scripts/build-farm-client.mjs` 复用既有 esbuild loader，`scripts/build.mjs` 同时生成菜园 client/server；新增 client freshness/单文件分发守卫，删除旧的 `extensions/farm/client.js` 精确 736 行上限。作者模块均小于 400 行并带 `@ts-check`。workflow 的两处生成物差异守卫也包含 farm client。
- 为保持发布版本与内容一一对应，隔离源码候选使用未占用的 farm `4.2.2`（GitHub 远端无 `ext-farm-4.2.2` tag）。候选 client 为 95,447 bytes / SHA-256 `b2a1aa42732ade32108a74b9e8c6286297154f37261e553952f59dd87dd41200`；其 GitHub candidate registry 与离线官方 hash 仅供本地校验，未发布。
- CI 41380319515 的双平台构建、类型检查与 freshness 均通过；R08 在 Linux 私有候选中实际加载 4.2.2 并完成菜园/商店/工具/种子代表交互，client SHA 与 `b2a1aa42732ade32108a74b9e8c6286297154f37261e553952f59dd87dd41200` 相同。完整跨平台验收仍未完成，候选未发布。
- GitHub公开 farm 4.2.1 tag/bundle/registry/旧官方 hash保持原身份；Gitee公开与candidate仍为4.2.0/既有4.2.1，本轮不上传或修改。server、manifest之外的 assets、minGame与服务端玩法未变；无本地包发布。
- 本次只拆客户端代码，不改 farm server/merge/migration、币和物品、种植收获、帮工开关/75%经验规则，不实现真实多猪、稳定 ID 或网络功能。

## 2026-10-28 D01 G0 基线冻结（进行中，待独立 T01）

- G0 源码基线选用 `749f4cbac0e7114b60845c095c9b0e16e25a8442`（origin/main，已核验文档主线）；产品行为继续冻结在 RC5 `9e58204893646e547ca35ab1588f48d5c1a15893`。两者相差 9 个文件，只有 `.github/workflows/integrated-candidate.yml`、CHANGELOG/README/ROADMAP/screenshots；产品代码、资源、锁文件与生成产物无差异。
- 本地 `code/` 仍是 `98865316dc4fca60b2e5856cbf7de39816b05dd8`（落后 origin/main 102 个提交，含用户文档修改），未 reset/pull；`worktrees/release-rc5-20261027` 与 `worktrees/farm-natural-helper-20261027` 保持只读原状。
- 独立克隆与 G0 快照在 D01 任务目录 `src/piggy-g0` 与 `artifacts/g0-source.tar.gz`；快照排除 `.git`、`node_modules`、生成构建目录和个人配置，保留 `client.js`、`extensions/farm/server.js`、`packages/pet-core/src/data/art-revisions.js` 等随源码提交的生成文件。
- 旧 `organization-contracts-20261026` 的 171 项脏改动已逐件分类：发布附件回读检查交给 D02，审图工具交给 D06；生命周期契约与外部联动已在 RC5 中交付，交 D05 复核；其余为已交付或过期版本，不整体覆盖。文件级清单见 D01 任务记录，所有权见 `reports/ownership.json`。
- D01 只维护文档状态、根集成导入、生成产物与最终打包；D02-D06 的独立实现不在本任务内。本轮未运行产品测试、构建或 VM，基线 UI 验收由独立 T01 负责。

## 2026-10-27 菜园自然托管及RC5（已交付）

- [PR26](https://github.com/CLICGGER-TYPES/dsh-piggy/pull/26)已合并；不可变发行标签`v0.37.2-rc.5`，源码`9e58204893646e547ca35ab1588f48d5c1a15893`。游戏/npm双包0.37.2-rc.5，外壳仍0.6.8-rc.3；纸感菜园4.2.0、经典3.2.0。GitHub与Gitee均已公开；npm两包rc均为RC5，latest仍0.37.0，GitHub稳定版仍0.37.1。
- 用户批准自然托管：所有托管地按原成熟时间并行生长，帮工持续照料，成熟收仓，现有同种种子补种；缺种停空地。取消菜园旧批次、六小时停工与生产时薪预算，矿工/自动钓鱼不变。保留种植时间、已有施肥、种子/库存/等级。数值单见[natural-care](numbers/helper-natural-care-20261027.md)，存档仍v15／farm v5。
- 历史盲盒4.0.3、菜园4.1.5原版缺件已双渠道补回，匿名下载SHA256与原版一致。新菜园两版附件先上传回读后才晋级目录。明确安装/更新不再沿用一小时旧目录；旧代码回归失败、新代码通过。两渠道真实HTTP下载4.1.5→4.2.0升级：生长地1→6，777金币/4321菜币/12种子/7库存及种植时间保留。
- [发行源码CI40512103927](https://github.com/CLICGGER-TYPES/dsh-piggy/actions/runs/40512103927)：每平台2243项，Windows2239通过/4跳过，Linux2231通过/12跳过，零失败；构建、类型检查通过。自然托管专项14/14，包含离线一致、多季、缺种、查看幂等、旧数据、雇用前不倒填与超长离线明确失败。
- 公开精确包原生复验：[Windows19项40513215122](https://github.com/CLICGGER-TYPES/dsh-piggy/actions/runs/40513215122)，包含完整NSIS、五项离线选装、保留版本/进度、迁移、重启、卸载保档、split/stage、实际图标及便携包启动/正常退出；[Linux AppImage与真实DSH23项40515254474](https://github.com/CLICGGER-TYPES/dsh-piggy/actions/runs/40515254474)，包括激活/喂食/回复/刷新/宿主重启、桌宠联动/断线/合并/撤销，以及六地原生逐格点击、真实快照同时推进、成熟收仓144个/补种剩6种子、重复收仓不重发，pageerror0。输入为原生Win32/XTest，定位和读取用只读可访问树/CDP。
- GitHub17附件（含校验清单）：Windows/Linux、游戏、六个扩展及清单共14个文件匿名完整下载SHA256核对；Windows/Linux两项更新清单SHA512/大小核对。两个macOS二进制仅CI构建与GitHub服务器SHA256，未做完整回读或原生验收。npm571个文件与标签逐字节一致，公开tgz与CI发布文件相同，SRI核对。Gitee5文件匿名下载与CI一致，游戏SHA256及更新器SHA512核对。
- [夸克RC5 Windows完整版](https://pan.quark.cn/s/6b55bc9dc8c9)：10文件，8个正式附件来源SHA256核对，SDK上传成功，网盘完整列表名称/大小核对；夸克只供手动下载。Gitee仅保留RC5安装器，RC3/RC4的6个旧安装器/清单附件已在核对[RC3归档](https://pan.quark.cn/s/80a3aa07111e)、[RC4归档](https://pan.quark.cn/s/a1712a93536c)后移除；历史游戏包保留，旧发布页已补归档链接。
- 公开Linux首轮卡在Azure Ubuntu镜像下载、未进入游戏操作；换官方HTTPS镜像并去掉不必要的推荐包后通过。公开包验收直接运行下载的AppImage，跳过重复安装源码Electron；发行代码与标签不变。
- 已装菜园的玩家须在扩展页刷新，再更新到4.2.0；经典外观用3.2.0。安装器只补缺失项，不覆盖已有扩展版本。个人游玩AppImage、存档和原VM未修改，未新建本地VM。证据`deliverables/piggy-work/rc5-release-20261027/`。
- 验收工具待维护：Windows旧窗口矩形辅助小图有取景偏到桌面的情况，本轮不把它们用作视觉证据；已核对的安装器、图标、全屏原生图及真实输入/状态断言保持有效。后续单独修正截图取景。
- 后续：自动收获经验仍待用户答复，本版保持旧规则；目录/资源架构整理继续按下方任务推进。六款新猪和钓鱼动作继续暂缓。macOS、混合DPI、硬件GPU及原生Wayland未覆盖本轮原生验收。

## 2026-10-27 RC4正式发行与夸克交付（进行中）

- 用户确认README和贡献者后明确授权开始，版本为游戏/DSH0.37.2-rc.4、外壳0.6.8-rc.3；npm双包仅更新rc，稳定latest不变。
- 先发布六个扩展版本附件并核对GitHub/Gitee公开下载，再提升在线目录；经典菜园为独立手动变体，不加入安装器五项选择。
- 正式标签发布GitHub完整包及Gitee瘦包，核对全部附件、更新清单与精确内容；随后以官方NSIS、便携包、AppImage及公开npm包进行原生验收。Windows便携包增加独立启动/菜单/退出校验，不借用已安装程序。
- 新夸克交付包含完整Windows双包、扩展和校验说明；Gitee旧RC3先另行归档、回读核验后再删旧安装器与更新清单，保留历史游戏包。个人游玩实例不自动更新，测试只用云端VM。

## 2026-10-27 新图标原生验收与RC4交付准备（完成，待审阅发布）

- 用户要求先验收实际安装图标，再开始RC发布与夸克交付准备。候选游戏0.37.2-rc.4 / 外壳0.6.8-rc.3；尚未创建标签或发布npm、GitHub、Gitee、夸克。
- 修正正式Windows发行工作流仍走旧打包命令的遗漏：完整NSIS采用五项离线配置，便携版单独打包，检查更新清单指向NSIS；安装器和卸载程序显式采用指定ICO。
- 云端Windows验收覆盖Shell实际解码安装文件/应用/卸载程序/桌面与开始菜单快捷方式，以及原生桌面、开始菜单和托盘截图；原有16项安装器验收保留。Linux直接AppImage与真实DSH的17项重新验收，均不用本地物理GUI或新建本地VM。
- 统一审阅与待交付文件：`<artwork-workspace>/deliverables/piggy-review/rc4-preparation-20261027/`；过程日志放独立piggy-work目录。实际截图、受测源码、原始报告及SHA256统一保存；开始菜单/托盘XAML不可访问性通过实际截图与原生操作逐图复核，不冒充UIA自动通过。
- 公开扩展目录继续保留已发布版本，五项候选包逐件对照暂存目录哈希；经典菜园3.1.2是独立手动导入变体，不进入安装器五项选择。先发布附件并回读核验，再提升公开目录。
- [Windows安装器40494946162](https://github.com/CLICGGER-TYPES/dsh-piggy/actions/runs/40494946162)18项通过，受测源码2ddfe7f；实际安装器/应用/卸载程序/桌面及开始菜单快捷方式Shell图标一致，桌面/开始菜单/托盘实拍逐图通过。两类系统XAML无法由UIA读取的限制已如实记录，不影响真实鼠标与抓屏验收。
- [Linux直接AppImage与DSH40493209873](https://github.com/CLICGGER-TYPES/dsh-piggy/actions/runs/40493209873)17项通过，受测131018a、pageerror0；[CI40494621188](https://github.com/CLICGGER-TYPES/dsh-piggy/actions/runs/40494621188)每平台2226项，Windows2222通过/4跳过、Linux2214通过/12跳过，零失败。干净构建与提交产物一致检查已接入CI和发布流程；本次client.js仅统一依赖路径注释，执行代码不变，最终与云端受测bundle逐字节一致。
- README补本轮真实Windows安装与快捷方式截图；CHANGELOG已列RC4候选小节，旧公开RC3链接仍保留。npm双包只读预检通过、目标仅rc，尚未发布；夸克授权可用且空间充足，尚未上传。Windows完整NSIS与便携候选、Linux AppImage、游戏包、npm双包及6个独立扩展文件分别整理，含说明和校验清单。正式标签重建后的官方附件须重新核对，公开npm须发布后复验。
- 边界：macOS、混合DPI多屏、硬件GPU/原生Wayland未覆盖；便携版本轮只构建与哈希检查，未新增原生启动验收。未修改个人游玩实例、未新建本地VM。下一步由用户看实际图标效果并确认正式发布；六款新猪与钓鱼新动作继续暂缓。

## 2026-10-27 桌面图标准备记录（原生验收现已完成，见上）

- 用户提供猪脸原图，指定后续安装器、桌面/开始菜单快捷方式和应用图标采用此图；原图按原始字节保存，来源与哈希见`apps/desktop/artwork/PROVENANCE.md`。
- 已准备512px PNG、64px托盘PNG及Windows六档ICO并接入现有打包路径；不改版本号，不发版，不替换本地游玩AppImage。
- 下一次重打外壳时验收实际安装器/桌面/开始菜单/托盘图标。下方d53f040工程验收包仍是此前已验收图标，不能将本次素材变更追记为已在该包实测。

## 2026-10-27 剩余候选整合与精确包验收（完成，未发布）

- 用户授权先完成整合和候选验收，再讨论新RC与夸克；本轮不发布、不上传、不替换个人游玩AppImage或存档。PR [#23](https://github.com/CLICGGER-TYPES/dsh-piggy/pull/23)已合并，提交`f2878a3`，保留20/21/22及原作者历史。
- 整合可选DSH外部桌宠、Linux辅助窗口通知/显示变动/舞台修复、5张精确去腮红资源与内容缓存。外部模式显式许可、内嵌暂停、工作独占投递与队列、预览/备份/原生确认/退役/撤销；默认仍各养各的。
- 实际验收补修：双窗口漏接external桥、断线仍标已连接、弹层轮询销毁滚动容器，以及合并/撤销后余额与摘要未及时刷新。弹层改挂稳定面板层，保留同阶段滚动并释放旧监听；摘要沿当前配对连接读取，不重新选桌宠。
- [全量CI](https://github.com/CLICGGER-TYPES/dsh-piggy/actions/runs/40487995512)：每平台2225项，Windows2221通过/4平台跳过，Linux2213通过/12平台跳过，零失败；构建与类型检查通过。
- [Windows原生安装器](https://github.com/CLICGGER-TYPES/dsh-piggy/actions/runs/40487988819)16项通过：默认/单项/全部/返回/取消/改选、已有版本/进度保留、重启、默认piggy路径迁移、首次孵化、卸载保档及split/stage联动许可。五个离线可选扩展随完整NSIS包，默认不选。
- [Linux直接AppImage及真实DSH](https://github.com/CLICGGER-TYPES/dsh-piggy/actions/runs/40487988862)17项通过：实际tgz安装、旧目录361文件不动、AppImage游戏351文件与npm包逐字节相同、两模式/许可重启、喂食/摸背回复/刷新、连接只照顾桌面猪、断线冻结/宿主重启/离线切回、真实轮询后弹层节点与位置不变、取消预览、原生确认合并、撤销。界面与存档都核对余额：合并1500/6苹果，撤销后桌面1000/4、内嵌500/2，页面错误0。
- 原生受测提交`d53f040`；全部用托管虚拟机和原生鼠标/键盘，未启动本地VM或物理GUI。Windows单屏100%；Linux Xvfb/Openbox/picom软件显示、FUSE直接AppImage，`--no-sandbox --disable-gpu --ozone-platform=x11`。macOS、混合DPI多屏、硬件GPU与原生Wayland未覆盖；没有新增真实模型调用，不把旧ARK证据冒充本轮。公开npm精确版本须实际发布后再验。
- 公开`extensions/registry*.json`与9989a6c字节一致；待发目录单放`release/candidates/extensions`，先附件上传回读再晋级目录。候选沿用内部游戏rc.4/外壳rc.3标识，不代表公开发行；GitHub公开RC仍rc.3，稳定版0.37.1。
- 工作证据`deliverables/piggy-work/integrated-candidate-20261027/`；统一用户审阅`deliverables/piggy-review/integrated-candidate-20261027/index.html`。新RC编号、渠道与夸克交付范围下一步讨论，六款新猪/钓鱼动作继续暂缓，目录/资源架构整理留后续。

## 2026-10-27 整合后先完成Windows离线安装器

- 用户明确要求整合20/21，先做到Windows安装器和五个离线可选扩展；新RC与夸克交付待前项完成后另议，本轮不发布。
- PR20、21均已按已验收HEAD正常合并，保留作者提交；主线6e2d052。安装器独立分支feat/windows-offline-installer-20261027基于该主线实现。
- 扩展包随完整安装器：五项默认不选，只补缺失、保留已有版本和进度；通过既有导入路由进入Worker，未孵化延后。官方包离线校验不请求在线目录，内部导入不消费待显示消息；两种桌面窗口共用。
- 已完成：安装器PR [#22](https://github.com/CLICGGER-TYPES/dsh-piggy/pull/22)已合并，保留20/21；工程验收源码5ab135d，合并58cb3dd。公开版本号未改，不创建新RC、不上传夸克。
- [Windows/Linux回归](https://github.com/CLICGGER-TYPES/dsh-piggy/actions/runs/40468911150)：每平台2068项，Windows2064通过/4平台跳过，Linux2056通过/12平台跳过，零失败；构建、类型检查通过。
- [Windows原生验收](https://github.com/CLICGGER-TYPES/dsh-piggy/actions/runs/40468906846)：完整安装器构建成功，14项流程通过，覆盖全不选、单选、全选、返回保留勾选、取消、覆盖改选、重启、已有扩展版本/进度、默认piggy路径迁移、首次孵化和卸载保档。实际安装版使用不可连接代理；仅原生鼠标输入，可访问树只读定位。人工查看默认/单选/全选及孵化后菜单截图，五项完整显示。测试环境Windows Server 2025单屏100%，不据此声称混合DPI或macOS通过。
- 证据与工程安装包：`<artwork-workspace>/deliverables/piggy-work/windows-installer-20261027/`；用户审阅文件统一放`<artwork-workspace>/deliverables/piggy-review/windows-installer-20261027/`。本轮未操作个人游玩存档、未启动本地测试VM。后续新RC、夸克交付按用户要求另议。

## 2026-10-27 桌面默认数据目录整理（代码修复，未发布）

- 用户要求默认存档目录统一为piggy，并明确要求修改代码、Git推送。普通窗口与透明舞台已改用同一套路径规则：Windows `%APPDATA%\piggy\`、Linux `~/.local/share/piggy/`（支持XDG）、macOS `~/Library/Application Support/piggy/`；存档与扩展直接放根目录。
- 升级迁移复制旧存档、扩展、备份、设置和已下载游戏版本，旧目录保留；运行中旧猪拒绝迁移，已有新存档不覆盖，目标冲突保留现场，中断可恢复。独立profile不跨目录找猪，DSH插件不改位置，存档字段和版本不变。
- 路径/迁移/启动/舞台专项47项通过，新增模块类型检查通过；Windows/macOS仅路径与文件协议回归，未新增原生GUI验收。宿主可用内存不足8GiB，未启动VM或物理机GUI、未重打安装包。现有本地AppImage尚不含本次修复。

## 2026-10-26 0.37.2-rc.3 已发布

- 游戏/DSH插件 `0.37.2-rc.3`，配套外壳 `0.6.8-rc.2`，存档 v15。不可变标签提交 `b4e47a8d8cd8bc9207aa4e4e46e7e147e82ca23b`，保留PR15全部作者提交；[GitHub](https://github.com/CLICGGER-TYPES/dsh-piggy/releases/tag/v0.37.2-rc.3)、[Gitee](https://gitee.com/clicgger/dsh-piggy/releases/tag/v0.37.2-rc.3)均已公开。npm双包rc均为本版，latest仍0.37.0；GitHub稳定版仍0.37.1。
- 2027项：2015通过、0失败、12平台跳过；build/typecheck及两渠道构建通过。默认双窗口，透明舞台继续通过 `--window-mode=stage` 选择。
- 本轮修复：装扮按显示比例缩放/跟随翻面，Linux居中帽子绘制范围，非方形PNG等比与同名重导入，放大后菜单被猪遮住，以及PR15异步外壳与舞台的生命周期衔接。贴心默认口头禅改为「有我呢」，旧默认「懂吗」随加载替换。
- 桌面和DSH均可手动查看测试版，不主动提示、不亮红点；插件核对npm精确版本后给出安装指引，由DSH执行安装。实际DSH 0.2.1-rc.2/687f282虚拟机浏览器中孵化、菜单、版本选择、刷新复验通过，相关页面错误0。
- Linux最终候选split/stage/500%装扮/真实ZIP导入与同名重导入通过；实际AppImage启动、菜单和正常退出通过。Windows系统125%下，GitHub实际安装版从外壳rc.1升级rc.2，双击QA快捷方式冷启动、原生菜单、存档身份保留、split和stage/500%通过；本轮候选托盘恢复500%→100%通过。
- GitHub14附件逐件匹配远端SHA256、4个更新清单条目SHA512通过；CI游戏335文件与受测游戏逐字节一致，公开npm双包与CI包一致（相对最初本地候选仅多docs/README.md）。
- Gitee新5件公开下载SHA256验证通过，旧RC2两个安装器和rc.yml已移除；旧游戏包和在线扩展继续保留。夸克历史现14版本/75文件，其中6版本有完整Windows双包；[历史下载](https://pan.quark.cn/s/a4484e98dec8)。Quark不作为自动更新二进制源。
- 边界：用户原始Windows500%自动消失/双击无响应尚未同条件复现，不因恢复入口可用而结案；macOS、混合DPI多屏、实时系统缩放切换未完成原生验收。Gitee瘦安装包未另做原生首次下载验收。六款新猪与钓鱼新动作继续暂缓。
- 本轮自建Windows克隆及其磁盘/NVRAM/TPM、Linux私有应用和临时文件已清理；原Windows保持关闭、原Linux保持运行。用户本地试用实例按其要求启动了上次同步版本，未自动替换为RC3。
- 完整证据：`<artwork-workspace>/deliverables/piggy-work/rc3-20261026/QA.md`、`github-digests-final.json`、`npm-published-verified.json`、`gitee-published.json`、`gitee-cleanup-verified.json`及两份cleanup.json。

- 补充：RC3 已同步[夸克预发布 Windows 完整版](https://pan.quark.cn/s/62eefaa3c173)，共10文件，远端名称/大小与8个官方附件校验值已核对。另以独立 DSH_HOME 直接安装公开 npm 精确版本，在 Linux VM 真实 DSH 0.2.1-rc.2 中完成激活、背包喂食、带回复台词接话、浏览器刷新和宿主重启；口头禅旧默认迁移与物品消耗保留通过，浏览器 pageerror 0。回复前置条件为私有存档饱食90与台词历史，随后喂食和回复均用原生鼠标，不伪造响应。证据 `deliverables/piggy-work/dsh-public-rc3-20261026/`。

## 2026-10-26 Gitee 同步 rc.2

- 用户要求同步 `v0.37.2-rc.2`；原 Gitee CI 缺桌面测试依赖，工作流修复 `dfc0135` 已进入 main，原标签不移动。
- 重建 `40255578365` 成功，1889/1889 测试通过，游戏与外壳渠道扫描通过；游戏包保留 rc.2 的 DSH 零参数激活修复。
- Gitee 仓库附件触及 1GiB 配额。用户明确授权清理旧安装包、只保留最新；旧安装器和更新清单先完整备份并核验，再移除，旧游戏包和在线扩展附件保留。
- [x] Gitee rc.2 五个附件全部上传并从公开地址下载核对 SHA256，安装清单 SHA512 一致；旧安装器与更新清单共 15 个附件移除，释放 970,735,080 字节，远端核对仅 rc.2 留有安装器。
- [x] 用户要求旧国内版本归档夸克；13 个版本、68 个文件、1,006,745,458 字节上传完成并逐目录核对名称/大小，其中 5 个版本有完整 Windows 两包。位置 `piggy/历史版本/国内旧版归档-20261026`，[下载](https://pan.quark.cn/s/a4484e98dec8)。早期已无安装器的版本不虚称完整安装版；旧游戏包是现有瘦安装器首次启动依赖，继续保留在 Gitee。
- README 区分 Gitee 当前 RC 安装器与 GitHub/夸克正式版入口。Gitee 桌面更新模块实际刷新可列出 rc.2，兼容性检查未阻止安装；测试版仍需手动展开，不新增 RC 推送策略。
- 游戏 `0.37.2-rc.2`，外壳 `0.6.8-rc.1`，存档 v15。本轮未新增 Windows 原生安装器验收。
- 发布、下载校验、备份及清理证据：`<artwork-workspace>/deliverables/piggy-work/gitee-rc2-20261026/`；以 `published.json` 和 `cleanup-verified.json` 为完成凭据。

## 后续安排（2026-10-26）

| 事项 | 状态与下一步 |
|---|---|
| PR15与透明舞台组合 | 已随RC3发布；默认双窗口保留。 |
| 特殊外观与平台回归 | 本轮单屏回归完成；继续补macOS、混合DPI多屏、实时系统缩放切换和Gitee瘦安装器首启。 |
| Windows真实反馈 | 500%自动消失与双击无响应继续收集原始日志，不以当前测试通过替代同条件复现。 |
| 国内下载 | Gitee最新安装器+夸克旧版归档已完成；独立直连托管源仍待选定，不把网盘分享页当自动更新源。 |
| 外部桌宠模式（Issue #14） | PR23已整合并通过候选验收；尚未公开发布，公开npm精确版本安装待新RC。 |
| 菜园后续调整 | 等用户反馈，再按已批准的清爽平涂纸感方向调整。 |
| 六款新猪与钓鱼新动作 | 六款新猪已于 2026-11-06 接入（两项职业解锁 + 四项直接可用）；钓鱼攻击动作仍暂缓。 |

npm双包可信发布、README整理、rc.2 DSH网页激活修复已完成，不再作为未开发项目重复列入。以下旧段落中的“未发布/未绑定/Draft”等为当时记录，不代表当前状态。


## 2026-10-25 0.37.2-rc.2已发布

- [x] GitHub预发布v0.37.2-rc.2已公开，npm双包rc已更新；GitHub稳定版仍v0.37.1，npm latest仍0.37.0。
- [x] 修复DSH客户端把Cordis Context当舞台配置读stage导致的激活失败。1889项、类型检查、最终npm包Linux VM页面激活/鼠标面板/刷新通过。
- [x] GitHub三平台构建成功；14个附件下载核对SHA256及更新清单SHA512。npm包与CI包逐字节一致，所有VM受测文件一致，仅npm自动多带一份docs/README.md。335个游戏文件核对，唯一差异为编译器模块路径注释。
- [x] 外壳代码/版本仍0.6.8-rc.1，存档v15。新生成安装器本轮未再原生安装验收；本轮原生界面验收仅DSH网页。不切Gitee或网盘。
- 发布：https://github.com/CLICGGER-TYPES/dsh-piggy/releases/tag/v0.37.2-rc.2
- 证据：`<artwork-workspace>/deliverables/piggy-work/release-rc2-20261025/`；审阅：`<artwork-workspace>/deliverables/piggy-review/rc-0.37.2-rc.2/`。


## 2026-10-25 DSH网页RC激活失败反馈（rc.2已修复发布）

- [x] 用户已更正为浏览器激活失败，其他插件的服务端未激活提示与猪无关。实际npm rc.1在Linux VM浏览器复现，原因为Cordis Context被当作舞台选项读取stage。修复提交30296b2（fix/dsh-client-activation-20261025），1889测试/类型检查、VM激活/右键面板/刷新通过。已发布GitHub及npm双包0.37.2-rc.2；公开rc.1不改写，GitHub发布说明保留已知问题。证据：`<artwork-workspace>/deliverables/piggy-work/dsh-activation-20261025/REPORT.md`。

## 正式版 0.37.1 / 外壳 0.6.7（2026-10-21）

- [x] 用户确认正式发版；版本号、README 实拍、CHANGELOG 和别名包同步，存档 v14 不变。
- [x] 发布前修复礼包/签到奖励回执覆盖当次台词与回复：合并同批显示，保留最新回复 ID，不重复发奖。旧 bundle 复现失败、修后通过；Linux 虚拟机原生点礼包三次时点采样都保留奖励和原台词。1360 项测试、构建、类型检查通过。
- [x] GitHub 正式版发布，10 个附件下载后 SHA256 与发布元数据一致，三份外壳清单 SHA512 与对应包一致；Gitee 本机同步代码/标签，Windows 两包、游戏两文件与 latest.yml 共 5 个附件发布。CI 两渠道 1360 项测试通过；标签固定在 `4d42102`，未移动。
- [x] 夸克正式版 7 个文件上传并核对名称/大小，位置 `piggy/最新版本/v0.37.1`；旧快捷文件和 rc.5 目录移至历史备份，未删除。[下载链接](https://pan.quark.cn/s/0ef88e5bda2d)已加入 README 与两渠道发行说明。
- [x] 用户同意后清理 Gitee rc.2 两个旧 Windows 包及 rc.yml，完整备份、SHA256 与安装清单 SHA512 核验；游戏包和其他版本保留。
- [ ] npm 由维护者手动发布，未代发。

## 2026-10-21 状态提示返修（已随 0.37.1 发布）

- [x] 用户确认[12 种性格方案](design/personality-dialogue.md)：原“大姐姐”改贴心、暴躁改傲娇、普通改温和，新增黏人/害羞/好奇/调皮/呆萌/认真。旧键和用户口头禅/签名/改性格次数保留，不重抽；1008 句原文、回复、原表顺序不变，834 句人工标注性格，174 句通用。选词过滤其他性格专属句，按原表下标记最近三句；1357 项测试、构建、类型检查通过。Linux 虚拟机居民卡实际切换全部 12 种并显示匹配台词，原生回复只触发 reply、心情 50→53，无误触摸摸。Windows/macOS 本轮未实机覆盖。

- [x] 开着面板跨屏拖动：原面板被打开时保存的 workArea 夹在主屏，松手才更新。拖动中改用全桌面夹取，冻结的对齐方向和尺寸保持；Linux 双屏虚拟机原生鼠标往返三次，上方/下方布局均通过。副屏按住停留时，右缘偏差修前 575px、修后 0px；1352 项测试、类型检查通过。Windows/macOS 和混合缩放未实机覆盖，需更新外壳。
- [x] 用户同意[500 句陪伴稿](numbers/lines-expansion-20261021.md)，已接入 50 个现有场景，100 个回复选项；主表共 808 句，原 308 句及其顺序/回复保留，触发频率与回复奖励不变。台词数据分为两个小表，守住单文件 400 行限制；全量 1352 项、构建、类型检查通过。
- [x] 用户同意[追加 200 句黑色幽默稿](numbers/lines-dark-humor-20261021.md)，已接入 20 个现有场景。共新增 700 句，主表总计 1008 句；长度、完全重复及原 308 句保留检查通过，1352 项/构建/类型检查通过。性格关联已按用户确认的第二稿接入。

- [x] 面板切页采用固定透明外框：旧版状态/首页切换瞬时偏移 114px，修后上下布局各 4 轮切换锚边不动。补测发现重新显示窗口后焦点暂空，面板内原生点击会先触发收起；按真实内容区域判定，保留透明空白和桌面外部点击收起。Linux 虚拟机原生录屏回归；Windows/macOS 未实机测试。
- [x] 居民卡按用户确认限制新名字最多 5 字，输入/核心同限；旧档长名字不截断、显示换行。Linux 虚拟机输入六字只保留五字、保存五字成功、直接提交六字被拒绝。
- [x] 导出[当前主台词全集](numbers/lines-current-20261021.md)：71 场景、1008 条及回复选项，包含用户确认的 700 条扩充。
- [ ] 所有形态/皮肤摸摸小手与高清：当前仍为普通猪原 GIF（112px、五帧、每帧 60ms）。两张 AI 高清试样未通过保形自查，未进 assets；已找到旧视频独立手图，可用原猪图分层出样，需审图和逐形态帽子/头部接触校准。

- [x] 体型变化后右侧裁切：现场日志显示猪右缘越出新窗口 22px；虚拟机按相同落地偏移及缩小流程复现越出 24px。外框尺寸变化时撤回旧窗口锚点，由既有屏幕脚底坐标定位新框；修后 65px 猪完整位于 364px 窗口内，脚底屏幕坐标保持不变。窗口尺寸不变的落地仍保留原锚点，避免重新引入落地跳动；旧逻辑失败测试及修后回归均已验证。逐帧检查还复现缩小时两帧旧画面被新 shape 切碎，Linux 外壳改为等新尺寸画面提交后恢复精确轮廓；原生录屏复验不再出现碎片裁切，该部分需要更新外壳。

- [x] 商店药品货架新增正常、胖胖、巨胖、锁定、初始五种药水，按用户确认统一 100 金币。前三瓶改变真实体重，锁定只固定胖瘦，初始只解锁；病态和死亡正常显示。复用三套现有动作图，核心、旧档与前端回归通过；Linux 虚拟机原生购买五瓶实扣 500 金币，背包换胖/巨胖、锁定、改变真实体重后仍巨胖、解除后恢复正常通过。见[设计稿](design/body-shape-potions.md)，全量 1341 项、构建、类型检查与经济模拟通过，未发布。

- [x] 抛掷适配多屏：弹道按所有工作区的连通范围碰撞，内侧屏缝可穿过，外沿及错位空白反弹；透明窗口同样按整个桌面夹取。双屏 Linux 虚拟机 Electron 200% 缩放原生鼠标在主屏内松手，旧版留在主屏，修后飞入副屏并落地；录屏 918 帧均可追踪猪本体。新增左右/负坐标/上下/错位/空隙弹道与窗口驱动回归，全量 1328 项、构建和类型检查通过。Windows/macOS、混合缩放、原生上下排列本轮未测（上下排列已测纯物理）；现场预览同步，尚未发版。

- [x] 双屏拖动闪烁：双屏 Linux 虚拟机原生拖动与桌面录屏复现跨缝时整窗跳 392 个逻辑像素；窗口改为按整个桌面外沿夹取，不再按当前单屏夹取。相同路线三次跨缝，修后最大原生窗口步长 20px（正常指针步长），未再出现整窗横跳；接缝附近松手的整窗跳动由 261px 降为 0px，普通定位和显示器对账同样按整个桌面外沿夹取，立绘横向仅允许跨过相连屏幕。该项位于桌面外壳，仅热更新游戏包不能带上；发版时需更新外壳。混合缩放与 Windows/macOS 本轮未测。
- [x] 对话开菜单跳位/截断：取消菜单打开后移到侧边并缩窄到 180px 的规则，保留猪头上的原坐标和 268px 宽度；菜单显示后抬高已有对话窗口，不重播对话或重置滚动。虚拟机实际画面、长文字原生滚轮到底、原生回复点击验证通过，回复没有触发摸摸；1322 项测试、构建与类型检查通过，现场预览同步，尚未发版。
- [x] 拖动/抛掷定位返修：复现落地撤销 translate 后约 111px 的瞬移及原生窗口挪动导致的数帧错位/裁切；把落点偏移提交为当前窗口内的固定锚点，开始拖动不单独清偏移，松手起飞不插入普通摆放，几何未同步时下一帧重试。Linux 虚拟机 100% / 200% 原生鼠标及真实桌面录屏，验证快速甩出回弹、落地后再抓取、慢放，三个修后场景各采样 1051 帧；1317 项测试、构建和类型检查通过。Windows/macOS 本轮未测，尚未发版。
- [x] 按用户反馈停止脏状态的倒地蚊子整图和饿状态的食盆整图；保留原猪及已有皮肤。脏状态继续用既有苍蝇，饥饿提示改成独立头顶食物想象泡。
- [x] 用户审图后重新实现饥饿云朵想象泡：右上方浅色云朵、内部胡萝卜、左下圆点朝猪头，不再直接替换成空白字符；Linux 虚拟机 200% 缩放核对面板开关两种画面，缩小云朵留足右缘空间，构建、类型检查与 1313 项测试通过。
- [x] Linux 测试虚拟机 200% 缩放对照 rc.5：脏、饿均保留原猪，薄荷皮肤饥饿仍保留皮肤，恢复正常隐藏食物泡，死亡仍显示死亡图；讲话时食物泡隐藏，日历原生点击只触发签到。面板打开保持食物泡位置，向右避开状态栏；构建、类型检查、1313 项测试通过。Windows/macOS 本轮未测。
- [ ] 其他状态的点缀先提方案：孤单的小雨云、开心的音符/星光、治愈后的短暂亮点；未获用户审定前不接入。
- [x] 用户选定 D 简化云朵：已采用审稿路径、签到/礼盒同款颜色和描边、浅色阴影及内部胡萝卜。修复右侧云朵呼吸时被原生窗口形状裁切，固定预留空间避免显隐改窗口大小；Linux 虚拟机 200% 缩放检查面板开关画面，构建、类型检查及 1314 项测试通过，尚未发布。
- [x] 修复打开菜单时饥饿泡下跳：删除面板打开时 top 从 -40px 改为 4px 的覆盖规则，固定在猪头右上方并横向避开状态栏。Linux 虚拟机原生鼠标四次切换、61 帧采样：修前两种纵坐标相差 44px，修后只有一种布局坐标；1314 项测试、构建和类型检查通过，现场预览同步，未发布。

## 2026-10-21 RC 0.37.1-rc.5

- [x] 普通猪摸摸采用用户提供并审核的原 GIF 五帧，300ms 循环；按住循环、松手收尾；设置提供小手开关。旧 v03–v06 留在研究目录，不随游戏加载。
- [x] 对话回复提前排除摸猪手势；长正文及回复在固定高度内滚动。主机 1311 项测试、构建与类型检查通过；浏览器实际 20 帧与原 GIF 同尺寸绘制 RGBA 差异 0。
- [x] Linux 测试虚拟机在 100% / 200% 缩放下，用原生鼠标验证签到、礼包和回复；包含面板打开、拖动后再点及预览档副本。用户授权先发测试版，外壳沿用 0.6.7-rc.3，存档 v14。
- [ ] 用户反馈「点日历 / 礼物却触发摸摸」尚未复现，继续收集复现条件；本版不能关闭此问题。
- [ ] Windows、macOS 与混合缩放多显示器新增动画回归。

**本页是唯一的待办清单**（2026-10-19 更新）。HANDOFF 与项目总目录 README 只交代当前状态和本页链接；任务卡记录执行证据，不另开待办。旧版完整内容见[归档路线图（2026-10-15）](archive/ROADMAP-2026-10-15-before-runtime-cleanup.md)，更早的[09-30 路线图](archive/ROADMAP-2026-09-30.md)和[历史任务索引](archive/tasks/README.md)。

## 2026-10-20 RC 0.37.1-rc.4 发布

- [x] 魔法师十动作：用户同意暂用 10 月 18 日预览版，替换成品、同步素材出处与取景。图片顶部透明边距至少 8px；Windows 实际换肤、待机、摸摸帽尖完整。其余八动作未逐个触发。
- [x] 修复立绘异步过渡覆盖较新摸摸反馈的竞态；回归测试修前失败、修后通过。
- [x] 现代菜园 4.0.10：实际商店滚动容器补稳定标识，DSH 重画前后保持 scrollTop=500（旧版回到 0）。
- [x] 经典菜园 3.1.0：以 3.0.0 画面接入当前服务端/存档，往返安装保留菜币与进度；拒绝用原始 3.0.0 降级读取 v4 数据。扩展版本实现按版本缓存，避免来回切换仍显示上一次画面。
- [x] DSH 实际导入 4.0.10 → 3.1.0 → 4.0.10 → 3.1.0：每次画面匹配版本，全部菜园数据不变；菜币 12345 保留。清枯苗、照料、播种、兑换 10 菜币均成功。对应扩展包随本轮发布。
- [x] Windows 隔离新档基线已见害羞、眨眼、台词；48h synthetic 离线自动吃9/洗4。候选客户端哈希核对一致，sleepy首次点击唤醒并显示台词、魔法师换肤/摸摸通过。用户原档故障未复现，不能据此关闭全部反馈；macOS、多显示器、本轮200%缩放未测。
- [x] PR #15 最新 e04deff 独立审查通过并已 APPROVE：1346 pass / 12 skip，build/typecheck 通过；本轮已Ready；2026-10-25解决冲突并整合，见顶部最新状态。
- [x] 已有 v0.37.1-rc.3 同步 Gitee，五个附件核对完成；本轮新修复不在该发行版，npm 未发布。
- [x] 用户授权发布本轮RC及配套扩展；GitHub/Gitee发布，npm由维护者手动操作。Issue #14仍是设计任务。

## 2026-10-18 RC 0.37.1-rc.3 集成

- [x] 分支 `rc/0.37.1-rc.3` 基于 main `b8f6c92`（v0.37.1-rc.2），合并 `fix/linux-pixman` `995b324` 与 PR #19 `fa2e9ee`（保留作者提交与署名）；CHANGELOG 文本冲突已人工合并，`main.js` 的启动形状与鼠标转发初始化合并为同一套逻辑。
- [x] 游戏/别名包升至 `0.37.1-rc.3`，外壳升至 `0.6.7-rc.3`，存档 v14 不变；CHANGELOG 新增 rc.3 小节，README、HANDOFF 与本节同步。
- [x] 主机全量 **1257/1257**、build/typecheck、`git diff --check` 通过；`client.js` 重建后无差异。
- [x] 用户试玩后要求带上手感一起发 RC：并入 `feat/feel-a`（Q 弹手感 A1+A2、拖动/抛掷/按钮返修、拿起即醒与皮肤睡图、混合缩放多屏 bounds 死循环修复）和 `fix/chubby-skin-note`；全量 **1297/1297**。
- [ ] 手感 B（浮层窗口，测试不卡则默认开）下一轮；混合缩放多屏、Windows、macOS 手感待实机；音效待试听。
- 两者均未并入本 RC；魔法师审图与 PR #15 的后续进展见 2026-10-19 小节。

## 2026-10-18 RC 0.37.1-rc.2 集成

- [x] 在 `worktrees/rc-0.37.1-rc.2` 合并存档导入导出候选（`9523a86`，含 pi/DSH 两侧复核修复）和桌面动作形状修复（`8504838`）；两笔合并无冲突。
- [x] 游戏/别名包升至 `0.37.1-rc.2`，外壳升至 `0.6.7-rc.2`，存档 v14 不变；CHANGELOG、README、HANDOFF 与存档传输说明同步。
- [x] 主机全量 **1231/1231**、build/typecheck、`git diff --check` 通过；`client.js` 已重建。未 push、未打标签、未发布，等待维护者验收。
- [ ] `tasks/results/vt5-pi/` 的真鼠标验收尚未产出带 VT-DONE 的 `summary.md`，本轮未纳入其缺陷修复。

## 2026-10-17 下一步

- [x] 用户要求设置增加存档导入/导出按钮；已确认[布局与交互设计稿](design/save-transfer.md)，候选已接入设置按钮并随 `0.37.1-rc.2` 集成分支交付，待验收后发布。
- [x] 完成存档传输候选核心验收：共用 ZIP、预览、自动备份、事务回滚、工作事件排空和桌面二进制保存桥已实现；DSH 正常 UI 跨目录导入、取消与自动备份已通过，Linux 隔离 rootful 显示环境下原生保存、预览取消/确认、自动备份与同档重开通过，默认 rootless 仍崩溃；Windows 原生保存、预览、确认导入和同 profile 重启已走通，导出与自动备份 ZIP 经主代理独立校验；重启后当前 state 文件未取回，不计该文件独立验证。主代理全量 1201/1201、构建/类型检查通过；rc.2 集成后主机全量 1231/1231。
- [x] 2026-10-17 复查 GitHub 后关闭已交付并验证的 Issue #16/#17/#18；#14 未实现；#19 后续已并入 `0.37.1-rc.3`，#15 仍有 P1，保持开放。
- [x] Linux 共享 GNOME/rootless Xwayland 的 pixman 启动崩溃已复现并修复，进入 `rc/0.37.1-rc.3`；修复为应用侧规避，目标环境启动/拖动/托盘退出连续 3 轮通过，证据见 `tasks/results/linux-pixman/REPORT.md`。
- [ ] Windows 实际系统 200% 与 macOS 远处透明区点击反馈仍待实机复验；胖体型换肤显示规则待用户决定。
- [x] PR #19 `fa2e9ee26b6ad4a34684ba89533c7b0637a3f9c3` 两份复审均判可合，已并入 `rc/0.37.1-rc.3`，保留作者提交与署名；VM 125%/200% 拖动、穿透点击与面板通过，多屏未测。PR #15 新 head `61c39599a525b42668f8fc55d3656bd17c9544ea` 仍有 P1（外壳安装前先关闭更新），保持 open 等作者修，不并入本 RC。
- [ ] npm 由维护者手动处理；2026-10-17 查询主包与别名包的 `latest` 仍是 0.37.0，尚无 `rc` dist-tag。
- [ ] #14 外部桌宠模式与取优合并继续先出完整设计，本次存档导入不隐式合并两只猪。
- [ ] 清理 Windows 自有 `%TEMP%\piggy-save-transfer-20261017` 测试目录及本轮自有 helper（当前 guest 目录仍在，最后控制台命令未可靠执行）；VM 已关机、锁已释放，host bridge 已停止。旧轮自有 TEMP 删除记录也仍待补核，不声称所有测试文件已清理。

## 当前基线与候选

| 项目 | 当前值 | 状态 |
|---|---|---|
| 当前主线 | `main`（`b8f6c92`）；集成分支 `rc/0.37.1-rc.3` | 集成分支游戏 0.37.1-rc.3、外壳 0.6.7-rc.3、存档 v14；公开 RC 为 0.37.1-rc.2；稳定发行版仍为 0.37.0 / 0.6.6 |
| 菜园扩展 | 4.0.9（最低游戏版本 0.37.0） | GitHub/Gitee 附件与目录已同步 |
| 矿洞扩展 | 3.0.1（最低游戏版本 0.36.0） | 两渠道附件与旧版兼容文件已同步 |
| 整合候选 | [`codex/runtime-037-candidate`](https://github.com/CLICGGER-TYPES/dsh-piggy/tree/codex/runtime-037-candidate) | PR #12/#13 的 A/B/C 与体验修复，准确阶段提交见[验证记录](guides/agent-adapters-validation.md)；完整候选已进入 main，原分支保留供复核，整合结果已随 RC 交付 |

历史阶段记录：PR #12/#13 的 A/B/C 候选曾在主机、Linux CLI、Windows 11 CLI 各完成 **1106/1106**；Esc 后续阶段 host **1115/1115**，Windows Node24 新增 Esc 测试 9/9。这些是对应历史版本的结果，不代表最新候选在三平台都跑过同一全量。

已合主线的整合候选客户端 SHA-256：`5476f34e95817e2aa28d09886572b5159dacb7d5ecfb66dac5eed0fb8008b8be`。主机全量 **1124/1124**、build/typecheck 通过。作者随后在原生 Windows / Node24 独立复核完整候选 **1124/1124**，构建和类型检查通过；[作者记录](https://github.com/CLICGGER-TYPES/dsh-piggy/pull/12#issuecomment-6191689370)。此前 Windows 动画相关 **9/9** 为历史单独执行；macOS 未验收。

## 今晚追加验收与发布（用户已授权）

用户在 2026-10-16 晚明确要求：检查 GitHub、修复并充分测试反馈、回复相关 Issue/PR、整理贡献者和发布署名；验收后先发 GitHub/Gitee RC，npm 留到明早由维护者处理。QEMU 虚拟机已授权使用，Gitee 认证已验证，凭据不落盘。

- [x] 查阅 #14 新回复、#15 PR、#16/#17/#18 Issue；#14 已回复设计范围，#15 已提交请求修改的审查，当前 head 不并入 RC。#15 自报 8 项失败和更新关闭收尾缺口需作者补齐。
- [x] 本体摸摸：原生 Linux 隔离桌面复现 pet ok 且响应有台词、前端气泡未显示；确认指针保护期间空快照覆盖 pending，修复为最新状态合并一次性事件。保留原 callback-only API，测试去重、取消、失焦、销毁与 timer 竞态。
- [x] 气泡裁剪：Win/Linux 固定外框覆盖较大小猪左侧气泡，开关不改框尺寸；Darwin 保持原 footprint，未提前声称修复 macOS。
- [x] #16 更新说明按版本保留滚动；Linux 隔离原生滚轮滚至 360，等待并触发宠物动作重绘后仍为 360。
- [x] #17 扩展连续点击串行发送；旧实现 3/3 行为回归失败，修后覆盖顺序、现有动作 barrier、业务拒绝、真实网络 reject、停止后取消。
- [x] #18 矿洞客户端修正未挖开目标格站位，3.0.1；不改数值或规则，双渠道目录与官方清单已重算，已发布。
- [x] 主代理整合回归 1154/1154、build/typecheck通过；修后客户端 SHA-256 `02f3d27998c372958faa8ab9511056a0cc05f59964c90c41a18b9480b23e5c25`。README 加入 Flappy-Boy 反馈贡献与致谢。
- [x] DSH 正常 UI 的农场跨地播种/浇水、矿洞两次敲击、本体/面板摸摸及刷新/服务重启持久化通过。用户指定的 pi/DeepSeek 视觉 skill 已实际启用；pi 运行中断，只计 partial，后续由 Luna 按截图与真实鼠标完成，未覆盖成熟收获或并发 UI 压力。
- [x] Windows 本体对照：系统仍 125%，Electron DPR 2 模拟；旧版点击未显示气泡，最终 fixed 可见。标准缩放菜单仅有 100/125，实际系统 200% 未覆盖；不把模拟写成目标系统验收。
- [x] Windows 正常退出后同隔离目录重开，摸摸次数 4 与记忆保留，最终恢复关机；两渠道各用全新 DSH 存档经正常 UI 在线装入 farm 4.0.9 / mine 3.0.1，实际 registry/bundle 200、哈希与版本一致，测试服务和临时档案已清理。
- [x] 农场 4.0.9 / 矿洞 3.0.1 双渠道附件先发后公开目录；#16～#18 已回复对应版本与致谢，#12/#13 补上 RC 交付感谢，#14/#15 的范围与审查回复也已完成。
- [x] GitHub 游戏 0.37.1-rc.1 / 外壳 0.6.7-rc.1 已发布，多平台与清单共 10 个附件；修正 GitHub provider 清单命名假设后，原标签补构建 run 38924172163 全部成功，未移动标签。
- [x] Gitee RC 从本机上传并核验游戏包、两份 Windows 程序与 rc.yml；清单 SHA-512 与安装包一致，RC 跳过稳定版清理。GitHub/Gitee 均为预发布，npm 本轮未执行。

本轮记录集中在本机总目录 `tasks/results/chat-bubble-20261016/`。Linux rootless 条件本轮再次确认 Xwayland/pixman SIGSEGV，后续已在 `0.37.1-rc.3` 修复（应用侧规避）；私有 rootful 的通过只代表隔离条件。macOS 未实机验收。RC 已按上述范围公开，不能写成全平台问题已修。

## RC 与 README 交付记录

- [x] 游戏/别名包升至 `0.37.1-rc.1`，外壳升至 `0.6.7-rc.1`，同步锁文件元数据和 CHANGELOG 精确版本小节；存档 v14、桌面协议 4 保持。
- [x] README 重排，区分当前稳定版与 RC 预发布；替换主菜单、小农场、大农场为候选真实截图，整理贡献者感谢。来源见[截图记录](screenshots/readme-rc-capture.md)。
- [x] 主代理最终 1154/1154、build/typecheck 通过；GitHub provider 使用各发行版下的 latest 清单，Gitee generic 使用 rc，RC 不触发稳定版清理。首次 GitHub CI 的清单名称错误已修正，原标签多平台补构建全绿。游戏包 308 文件与候选逐字节一致，扩展双渠道各 53 个下载哈希一致，全新存档正常 UI 在线安装均通过；README 在 1200px / 390px 本地 Markdown 预览下图片完整加载、无页面横向溢出。早期 1140 项准备阶段证据保留在本机总目录 `tasks/results/rc-readme-20261016/ACCEPTANCE.md`，最终证据见 `tasks/results/chat-bubble-20261016/ACCEPTANCE.md`。
- [x] 按用户授权，先发布 GitHub/Gitee 菜园 4.0.9 / 矿洞 3.0.1 附件，核验两渠道各 53 个文件 SHA-256，再公开两份扩展目录与官方清单。
- [x] 已提交、推送并创建 RC 标签；GitHub 多平台补构建全绿，Gitee 已从维护者本机发布并核验。npm 由维护者明早手动发，使用 `--tag rc`，保留稳定 `latest`。

0.37.1-rc.1 不包含 #14 外部桌宠模式；Linux 原 rootless 崩溃已在后续 `0.37.1-rc.3` 以应用侧规避修复，macOS 透明区反馈仍待实机复现。

## 体验验收阶段记录（RC 之前）

以下是本轮各阶段的原始验收范围，保留当时的提交与测试数字；“未提交/未发布”等描述只表示当时状态，当前状态以上方晚间发布记录为准。

本轮继续执行当前体验与验证工作，不因单个平台暂时失败就结束；新玩法和需用户拍板的设计仍保持暂缓。

- [x] PR #12/#13 整合、回复与主线收口；目录和任务资料整理。
- [x] 重复原生窗口设置、确认框焦点和宿主轮询丢焦点修复；1136 项测试及 Windows/DSH 对应验收。
- [x] Linux 启动 Xwayland/pixman_blt 崩溃：最小 Electron 序列（有旧缓冲 → 空形状 → resize → 真实形状）在共享 rootless 稳定复现；根因是空形状让 `winSize` 变空、`xwl_window_set_window_pixmap()` 跳过旧缓冲释放，新尺寸 damage 写进旧尺寸缓冲。修复为 Linux 先摆好尺寸/形状再显示；共享 rootless 启动、拖动、托盘退出连续 3 轮通过，详见 `tasks/results/linux-pixman/REPORT.md`。
- [x] Linux私有rootful隔离流程：纯QMP孵化/导入/购买播种完成；主代理用未经插桩9f33 main+a0 client独立复核两种取消焦点5秒、正常退出及同目录重开/锁恢复。540帧约90fps拖动已核验；此项仅限私有rootful，不代替原rootless目标验收。
- [x] Windows 安装版：实际 NSIS 构建、独立 appId/productName/存档的安装、启动、购买、正常退出重开和卸载通过；原 0.6.4 注册表/快捷方式哈希未变。测试机恢复原关机，临时进程/文件/锁已清理。
- [x] Windows 分数缩放与动态画面取证：125% 下改用宿主 QMP 原生 scanout，540帧/6秒、约90fps、最大间隔14.43ms；慢/快拖动抽查未见白块或第二只猪。未复现不能判定单帧残影已修，348个图像状态不等同应用呈现帧。
- [x] 本轮统一回归与取证收尾：再次1136/1136、build/typecheck通过；已知自有测试进程/文件/锁清理，Windows回off、Linux保留原running；未提交、推送或发布。原rootless崩溃继续保留为未完成项。

macOS 具体触发现象/测试环境、胖体型皮肤显示规则仍待用户信息/决定，不用猜测改动冒充完成。

执行边界：Linux子代理一次重启漏传隔离env，误启动默认配置目录后关闭。该目录无启动前基线，不能保证该次无写入；未擅自读取存档内容、删除或回滚目录。主代理已用固定env+CLI隔离脚本重做恢复/焦点检查。另有私有rootful中拖动后两次退出坐标点击仅收起面板、未确认命中Exit；最终清理自身PID，不列作第二次UI退出通过，也不据此认定生产缺陷。详见本轮验收报告。

本次继续验收的原始证据与限制见本机总目录 `tasks/results/experience-finish-20261016/ACCEPTANCE.md`。再次全量 **1136/1136**、build/typecheck 通过；Windows 两项已完成，Linux 原目标 rootless 崩溃仍未修复。私有 rootful 下旧/新 client 各3次短启动参数一致，新候选另稳定约15分钟；这不是原rootless条件的通过证明。

## 整合阶段记录

1. **体验修复与验证继续进行**：追蝴蝶与旋转/跳跃整段动画命中扫掠已修并完成几何复验；Linux 与 Windows 新版原生流程按下方实际覆盖记录。Windows 新版全新存档孵化已完成，macOS 未实机验证。用户随后要求继续修复，现于独立工作树排查 Linux/Windows 体验；保留下方限制和待办，不调整尚未确认的体型显示规则。
2. **整合收口**：作者已完成完整候选 Windows、DSH Desktop 和真实 OpenCode 联动复核，没有发现通用接入、提交恢复或 DSH 兼容阻断项。按用户后续指示将 `1e46ef3` 快进整合至 main，保留全部阶段提交与贡献署名；原 PR 按移植整合结果收口，不另发版。

## 体验问题与历史证据（暂停新功能）

本轮新修复：分数缩放回读可比已请求的窗口尺寸大 1px，静止拖动时旧入口会按零容差反复重设相同目标。现在仅对完全相同的请求应用已有 2px 回读容差；新的任一维 1px 目标变化仍保留零容差，真实偏移超过容差仍纠正。8 条行为回归在原代码为 1/8、修改后 8/8，主机全量 1132/1132、build/typecheck 通过。此修复针对重复原生调用，不据此宣称白块或单帧残影根因已修复。Windows 125% 原生静止按住对照中，约 1.6 秒的重复 setBounds 由 93 次降为 0；45 个移动步骤对应 45 次设置，输入物理位移 (-220,-90) 与实际 (-176,-72) DIP 一致，孵化/Esc/正常退出通过。两段录像共 355 帧，约 21.87/22.21fps，仍不足以排除单帧残影。Linux 原生复验通过孵化、静止按住 2 秒后拖至边缘、Esc、正常退出和实际存档锁创建/释放；窗口保持 356×284。主代理逐帧查看拖动片段 498 帧，52.41fps、最大间隔 34ms；测试前桌面已有背景宠物，已按初始截图与候选窗口坐标区分。修改尚未提交或推送，主线仍为 8f72f17。

继续验收发现并修复菜园确认框键盘焦点问题：4.0.8 打开购买框后 Tab 会进入背景，4.0.9 候选让购买/铲除确认接收焦点并限制 Tab/Shift+Tab，关闭后返回商品/地块；共享宿主重绘时保留这些按钮的焦点，不覆盖已转入弹窗或宿主编辑器的焦点。未改数量输入类型、范围、玩法或布局。扩展仍按三文件协议分发，客户端 645 行，已登记仅该文件 680 行临时上限；其他扩展仍 600 行。

当前本地候选客户端 SHA-256：`a0b806aeb22cde260c361d8c145b86310de7d71017edefbc2390dec3095db29a`。主代理复核全量 **1136/1136**、build/typecheck 通过；确认框和宿主轮询两类回归都已用旧实现证明失败。Windows 11 125% 的原生 QMP 操作及实际 EXE 便携测试包通过购买、播种、取消、Esc、标题栏关闭、最大化/还原、正常退出与保存恢复；鼠标/键盘取消后等待 5 秒仍保留商品或地块焦点，切到其他窗口后 5 秒不抢焦点。DSH 隔离 Chromium 1440×1000 的小/大农场通过对应焦点和宿主编辑器检查，首次提示、文件导入、刷新与重启持久化亦已覆盖。证据在本机总目录 `tasks/results/windows-farm-20261016/ACCEPTANCE.md`。

Linux 已在旧宿主客户端 `5476f34` 加新菜园 4.0.9 下完成原生购买、16 步 Tab 循环、除草/播种、铲除确认取消、正常退出；**新的 `a0b806a` 宿主客户端尚未完成原共享rootless条件下的 Linux 原生复验**：两次启动后 Xwayland 在 `libpixman/pixman_blt` SIGSEGV，Electron 随后退出。记录原始日志后已停止启动尝试、清理自身文件/锁，未手动重启 VM 或合成器；根因尚未确定。后续已补私有rootful下纯QMP流程，并由主代理以9f33/a0原文件独立完成焦点/保存恢复和拖动取证；仍不能替代原rootless崩溃的修复及目标验收。测试中另误发了一次纯 Wayland 启动命令，未作为验证结果。

全部改动仍在独立工作树，尚未提交、推送或发版。菜园 4.0.9 的两渠道目录及官方校验清单已生成，但对应下载包尚未发布；便携包仅为跳过签名和 EXE 资源编辑的测试构建。此前 Linux 上 NSIS 构建缺少 Wine；现已在 Windows 原生完成独立身份的 NSIS 安装/退出重开/卸载验收。测试安装包 SHA-256 `70982e7f4997e252254bc2503a8c5131779f661f88a61dc5058588d6148f7916`，主代理实际解包核对主进程/客户端哈希一致，未覆盖真实安装。

整合和目录核对后，暂停新玩法与功能开发，优先复现和诊断以下体验反馈。静态代码观察不作为根因结论：

- 魔法师皮肤静态帽顶（2026-10-18 排查）：`skin-wizard/idle.png`、`relaxed.png` 的帽顶在 PNG 里是平切的（alpha 上沿 y=18/256，顶行平边宽 38px，星星被切一半），不是显示层裁切；0.36.2 平涂迁移的提示词按旧 SVG 的裁切边界照抄，而 0.36.1 之前的无描边/描边稿都是完整尖顶。按本轮任务约束未改画；已修的是 Linux 原生窗口 shape 在喂食/玩耍时把上沿裁掉 4.49/3.72px（修后余量 11.51/12.06px）。重出 idle/relaxed 需用户审图；同设计的完整尖顶参考见本机总目录 `tasks/results/wizard-hat-clip/art-candidate/`，完整证据见同目录 `REPORT.md`。
- Linux 白块：补录慢/快两段真实 QMP 拖动，共 830 帧，实际约 50.1/48.9fps，最大帧间隔 31/28ms；逐帧图和颜色检查未发现白块、第二只猪或拖动反向跳跃。本次保留待机/反馈动画，现有分析器的松手后位移检查仍报 6.5/3.5px，不能写作全部通过。首次启动还遇到 Xwayland 崩溃，重开同一隔离候选后成功，根因未定。未据此宣称用户白块反馈已修复。证据：本机总目录 `tasks/results/linux-drag-film/results.json`。
- Windows 桌面抖动/单帧叠影：新版 Win11 125% 原生购买、双焦点 Esc、底部 motion reserve 空白点击穿透、拖动和正常退出重启持久化通过；场景由 1158,659 到 701,451，输入约 (-458,-209)，误差 1px，viewport 固定 356×284。当前原生 BitBlt 录制 132 帧，约 21.66fps、最大间隔 78.26ms，逐帧未见白块或第二只猪；仍不能排除单帧残影。新版全新存档孵化已通过。旧纸盒未响应点击的那轮原因未知；本轮纸盒已正常戳开，不能称为已修复。证据见本机总目录 `tasks/results/windows-hit-followup/`。
- Linux 新版原生流程：隔离新存档孵化、两焦点 Esc、底部空白点击穿透、viewport 固定 356×284 拖动（位移 -220,-70 精确对应）、正常 quit 与 `state.json.runtime.lock` 创建/释放通过。284 帧录像约 49.9fps、最大帧间隔 34ms，未见丢猪、反向步或重影；待机约 3.5px 仍使旧严格工具 FAIL。证据 `tasks/results/linux-motion-native/run-20261015T1450Z/results.json`；guest/SSH/lock 已清理，VM 已恢复关机。
- 换皮肤后猪变小：普通体型幼年猪的默认→薄荷→默认真实 DSH UI 复验差异 0px。扩展隔离 QA fixture（主代理独立重跑）发现胖体型默认→薄荷可见高度 68.3408→45.5622px，缩小约 33.3%；源码只在默认皮肤应用体重叠层及其尺寸，属于现有显示规则，暂不擅自改动，待用户验收决定。职业皮肤和带透明边框 PNG 均约 45.562px；测试 SVG 为 46.170px。强制自定义睡姿仅验证图片路径与 framing，不代表真实睡眠流程或用户存档已复现。证据在本机总目录 `tasks/results/skin-size-expanded/root-verification.json` 及 `tasks/results/skin-size-browser/latest/`。
- 小面板 Esc：已修复并完成主机 1115/1115、Windows Node24 新增 9/9，以及 Linux/Windows 两种焦点状态的原生验收。菜园内层弹窗逐层取消及大窗口返回面板在 Linux 通过；修复随独立候选交付，尚未发版。
- 小猪点击命中区域偏小：追蝴蝶修前 9/61 采样越界（最远约 4.08px）、修后 0/61。后续将 `motion-envelope.js` 整合到测量流程，按 `dp-spin` / `dp-jump` CSS `animationName` 计算整段运动范围；旋转 roll20/67 修前最大越界 30.206px、修后 0/67，cure14/59 修前最大 29.51px、修后 0/59；蝴蝶修后 0/61。窗口 outline 随尺寸固定预留，idle 时不计入 hit 区域；Darwin 保持原 footprint 未修。host 全量 1124/1124，build/typecheck 通过；Windows Node24 动画相关 9/9。几何探针强制动画，不等同自然复现。主代理统一验证证据见 `tasks/results/rotation-hit-probe/root-verification.json`。
- macOS：用户报告点击离猪很远的透明空白处也会显示/激活猪窗口，干扰其他应用。Linux 点测 (940,600) 时宠物焦点由 true 变 false，焦点落到终端；这不能证明 Mac 反馈。用户补充的系统、外壳版本和触发步骤尚未收到，Mac 未实机复现，不判定根因。

## 已确认的后续方向：DSH 外部桌宠模式

用户在 2026-10-16 确认 [#14](https://github.com/CLICGGER-TYPES/dsh-piggy/issues/14) 的产品方向，当前只记录，不纳入本轮体验修复或下一 RC 的已实现内容：

- 内嵌猪与桌面猪默认独立，保留分别养两只猪的用法。
- 允许 DSH、OpenCode 等 agent 通过通用接口联动同一只桌宠，作为可选用法。
- DSH 先提供可选“外部桌宠模式”入口，由用户点击切换；桌面已有猪时，先询问是否合并同步，不直接覆盖任一存档。
- 已获得的物品、解锁与奖励保留；猪的养成数据按更好的结果合并。具体字段的取优规则、冲突与同步语义需先设计和确认，不能直接对所有数值取最大值。
- 面板、命令、切换和合并流程形成完整方案后再实现；本轮不提前修改存档结构或数值规则。

## 暂缓项目

以下项目保留为以后重新排期的用户决定或技术事项，本阶段不启动：

- 帮工农具档未来用途；盲盒/扭蛋是否采用插画界面；胖胖体型是否使用反馈图；生日蛋糕是否奖励；5 张待定反馈图的去留；装扮入口重设计。
- 皮肤病 `allergy` 全身红点图已按用户要求撤下，先回退原立绘；后面换可爱的皮肤病反馈图再接回。
- **小猪表情叠层与徽章高光演出**：静态腮红/白点先清理；后续用运行时叠层做害羞/开心腮红渐入、徽章解锁星星演出。思路见 [pig-expression-overlays.md](design/pig-expression-overlays.md)，本轮不实现。
- 学校改版（[G3 数值单](numbers/G3-school.md)）、E 批次现实作息/城市天气（[方案](design/real-world-cycle.md)、[历史任务卡](archive/tasks/E-round.md)）、导演系统和游戏内社区。
- 扩展下载使用系统代理的实现。已知可行方向是 Node 24 环境代理支持；此前只获准处理超时重试。
- 帮工时钟回拨死区、桌面主进程拆分、接近文件行数上限的模块预拆、Gitee 附件空间管理，以及 GNOME 启动提示和屏幕顶边面板重叠等历史技术项。背景和原始状态保存在[归档路线图](archive/ROADMAP-2026-10-15-before-runtime-cleanup.md)。

## 最近完成

- PR #12/#13 的 A/B/C 候选与稳定 v0.37.0 基线整合，并完成主机 Node 26.11.1、Linux CLI Node 24.21.0、Windows 11 Node 24.21.0 的全量测试（每处 1106/1106）、构建和类型检查；该结果为历史整合阶段；后续候选随本轮独立分支交付。Linux/Windows 原生结果见下方记录，详见本机总目录任务卡 `tasks/2026-10-15-runtime-integration-and-cleanup.md`。
- DSH 插件实际加载、state/act、slash command、重启，以及隔离浏览器真实流程均已通过。用户授权后使用 Playwright 1.63 + Chromium headless 的独立 profile；正常 UI Continue、右键打开面板、孵化、商店买苹果 500→494、苹果 0→1；刷新和重启 DSH 后仍精确为 494/1。未用个人浏览器 profile 或真实 DSH_HOME。3 条 console 加载错误仅来自主动拦截 Google Fonts，没有其他 app error。证据：本机总目录 `tasks/results/runtime-c-dsh-ui/run-20261015T063137Z/result.json`。
- Linux 原生孵化、买苹果、本地导入菜园 4.0.8、小/大农场、兑换、买种子、两次退出重启后的存档，以及 HTTP 401/200/404 和重复重启去重均已通过。Esc 原生流程覆盖 pet focus 和 panel focus 两态；菜园中 dialog/popup 状态依次为 1/1→0/1→0/0→扩展关闭，panel focus 保持 true。证据：本机总目录 `tasks/results/runtime-c-linux-ui/ux-results.json`。Linux VM 临时文件、进程和锁已清理并恢复原关机状态。
- Win11 125%：完整源码包校验后实际启动，孵化、商店购买（494 金币/1 苹果）、透明区点击穿透、Esc、正常退出与重启持久化通过；退出后进程/存档锁释放。Windows 开发启动使用 Electron 44.5.1，未测安装器或 Windows 大农场。原先临时目录残缺/脚本启动错误已与产品结果分开；首轮 Network Service 日志没有确立根因。证据：本机总目录 `tasks/results/runtime-c-windows-ui/results.json`。
- 菜园 4.0.8 与游戏 0.37.0 的已审界面实现和 Linux VM 走查，记录见[农场界面验收](art/farm-ui-redraw.md)。
- **目录迁移**：11 项目录核验通过，8 棵 Git 工作树 HEAD 与脏文件 SHA 保留。活动 PR #12 物理路径保留，`worktrees/pr12-source` 为兼容入口。执行明细与核验结果见本机总目录 `tasks/results/directory-migration/execution-20261015T034356.445314Z.jsonl`、`tasks/results/directory-migration/root-verification.json`。

更早的已完成工作、历史分阶段结果与原始待办见[归档路线图](archive/ROADMAP-2026-10-15-before-runtime-cleanup.md)及 [CHANGELOG](../CHANGELOG.md)。
