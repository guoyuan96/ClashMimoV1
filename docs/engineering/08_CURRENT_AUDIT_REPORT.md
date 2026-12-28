> 历史文档（原为符号链接，2026-12-27 实体化入仓防断链）：文中 V2 名称/端口/目录为当时记录，当前身份与端口以 README 顶部与 docs/engineering/00、02、03 为准。
>
> **2026-12-29 审计更新（覆盖下方历史状态）**：ISO-009（单一 `Arc<Mutex<Shared>>`）已关闭——`Shared` 拆为 data/runtime/stats/ui 四把领域锁并定义锁序 data→runtime→stats→ui；`app.rs` 已拆 15 个 `app_parts` 片段；panic 钩子 + `lock_bg` 中毒恢复 + 后台线程监督重启已落地。ISO-001/ISO-008 的 Vue 真实渲染故障注入测试在 `node_modules` 安装后已真实执行通过（2026-12-29 Node 93/93 全过、0 skip）；ISO-005 真机 WKWebView 故障注入仍未做。本次审计另修：日志并发交错、v5 sudoers 误判、sudoers 文件不可读误报 upgradeRequired、state 迁移覆盖 mode、异步验证文案/手动节点保护、轮询误报内核重启、TUN 取消残留事务、写命令忽略内核 API 失败、traffic unwrap。Rust 72 passed/0 failed/1 ignored；未重新打包、未真机长测。

# 当前故障隔离审计报告（2026-12-25）

## 本轮完成

| ID | 等级 | 问题 | 修复/状态 |
|---|---|---|---|
| ISO-001 | P1 | 页面渲染异常可能向根组件传播 | 六页页面边界已存在；本轮新增真实 Vue runtime 故障注入测试代码，当前因依赖安装失败跳过，待 CI 实跑 |
| ISO-002 | P1 | 全屏错误遮罩妨碍继续操作 | 已改为非阻断式错误提示 |
| ISO-003 | P1 | 节点数据请求失败中断刷新链 | 已捕获并保留节点快照；独立业务数据继续刷新 |
| ISO-004 | P2 | 版本查询拖延刷新 | 改为独立异步请求，不阻塞代理数据刷新 |
| ISO-005 | P1 | Vue 静态导入/初始化失败时无基础窗口 | HTML 启动兜底壳 + 动态导入；macOS WebView 尚未验证 |
| ISO-006 | P1 | state IPC 失败后默认 false 被误当作真实关闭状态 | state schema 校验、loading/ready/error、首页明确未知、系统代理/TUN 开关在未知时禁用 |
| ISO-007 | P1 | 单个 IPC 调用可能无限等待 | 每个调用有独立前端等待期限；state 8 秒、其他 20 秒。注意不等于取消 Rust 后端任务 |
| ISO-008 | P1 | 页面 render 故障影响兄弟导航 | 实际 Vue renderer 测试已编写，当前环境 skip，未取得运行证据 |
| ISO-009 | P1 | Rust 共享状态锁与服务依赖耦合 | 未关闭，仍是发布阻断项 |

## 后端审计发现（未修复，不得忽略）

1. `src-tauri/src/app.rs` 的共享状态仍是单个 `Arc<Mutex<Shared>>`。
2. 静态计数约 176 处 `lock().unwrap()`。若锁被 panic 污染，后续 IPC 入口可能持续失败；粗暴忽略 poisoning 可能读取半更新状态，因此需要设计可验证的恢复协议，而不是全局替换 unwrap。
3. `state` 分支第二次获取共享锁已改为显式返回错误而不是直接 `unwrap()` panic；但这只覆盖该分支，不能解决全局 poisoning。`dispatch()` 仍集中处理大量 IPC 业务分支。现有 `ipc.rs/runstate.rs/config_tx.rs/state_store.rs/system_command.rs` 是基础拆分，但服务状态与锁粒度尚未按代理、订阅、TUN、日志、网络等领域独立。
4. `spawn_blocking` 只把同步工作移出异步执行器，不等于取消、隔离共享锁或隔离业务副作用。前端超时之后 Rust 操作可能继续运行；写操作超时应视为“结果未知”，必须通过后端幂等、补偿和状态对账处理。

## 下一阶段 P1 工作

- 画出 `Shared` 每个字段的读写者、锁持有时间、是否跨越文件/网络/系统命令调用。
- 将长 IO 和系统命令移出共享锁临界区；采用“读取必要快照→无锁执行外部操作→校验代次/版本→短临界区提交”的方式，防止慢接口占住全局锁。
- 按服务领域拆分状态与服务入口，定义锁顺序，防止跨锁死锁；对同一资源的写操作用窄范围事务锁，而不是一个全局业务锁。
- 为 poisoning、锁竞争、并发状态写入、单个 IPC 阻塞、后端异常 panic 建立 Rust 行为测试；证明一个业务服务异常不会让其他通道持续不可用。
- 建立 macOS CI，执行真实 Vue SFC 故障注入、Vite build、Rust test/Clippy、Tauri arm64/x86_64 构建及系统级测试。

## 本轮验证结果

- Node tests：59 total / 58 pass / 0 fail / 1 skip。
- JavaScript 与 Vue SFC `<script>` 语法检查：通过。
- Vue runtime 错误注入：skip，未验证。
- Vite build：未执行（npm 依赖安装超时）。
- Rust test/Clippy：未执行（环境无 Rust 工具链）。
- macOS Tauri/WebView/系统代理/TUN：未执行（当前为 Linux 环境）。

**结论：这是比上一轮更完整的故障隔离候选修复版，不是已通过商业发行门禁的最终发行版。ISO-009 仍为 P1 发布阻断。**

## 2026-12-26 恢复检查点

本次恢复以可访问的 `VueClashMimoV2-fault-isolation-candidate.zip` 为基线。跨窗口唯一未完成事项清单现为 `docs/engineering/09_MASTER_REMEDIATION_BACKLOG.md`。注意当前源码核对发现 `delay_all` 和 `trigger_node_switch` 仍有裸 `std::thread::spawn`，与此前对话中报告的线程创建失败修复不一致；这两项重新列为未完成，不能以历史口头报告替代源码证据。系统代理租约、看门狗严格只读等既有实现按当前源码保留。此次未做 Rust 编译或 macOS 真机验证。

## 2026-12-26 修复批次更新（源码 + 本地编译/单测；真机与长测未做）

> 口径：以下完成项仅代表源码修改 + `cargo test --offline`（临时副本，37/37 通过、0 warning）+ `node --test tests/*.test.mjs`（59 项 / 58 通过 / 0 失败 / 1 跳过）。Node 契约测试多为源码正则断言，不能替代行为测试；真机授权、TUN/系统代理、24–72h 长测均未执行。

- 前置：修复恢复包 `infra_config()` 被截断（裸 `json!({...}))` 且多右括号）导致 Rust 工程无法编译的问题。
- P0-005：后台线程统一命名创建并回报失败；`delay_all`/`download_test`/`query_proxy_ip_once`/`trigger_node_switch` 创建失败与 join panic 可感知；`polling_loop`/`watchdog_loop` 由 `spawn_supervised` 托管（panic 写 error.log 后 2/4/8/16 秒退避重启）；热更新/单实例/信号/启动恢复/关闭兜底/退出清理均有失败日志或降级；`bridge` 捕获 dispatch panic 并回滚状态；release 改 `panic="unwind"`。
- P0-002：新增 `lock_bg`（后台/分支取锁，锁中毒恢复并只记一次 error.log）/`lock_bg_with`（可注入回调，便于测试）；`dispatch` 入口与 `state` 查询保持 fail-closed；守卫 Drop 与 155 处 `lock().unwrap()` 已替换；补锁中毒行为测试。
- P0-001：`commit_state_guard`（dispatch 17 处）+ `commit_candidate_state`/`commit_candidate_state_at`（settings/save_kernel_config/save-global-extend）把状态写盘移出 `Shared` 锁，锁序统一 `STATE_SAVE_LOCK → Shared`，乐观等值校验 + 写盘失败回滚内存；后台 5 处 `save_state_logged` 改 `persist_after_unlock`（克隆快照→放锁→写盘）；补提交失败回滚行为测试。**剩余**：`Shared` 仍是单锁未按领域拆分；dispatch 命令级事务/幂等未做。
- P0-006：`run_cmd` 默认 10 秒硬超时（`osascript` 交互豁免），输出读线程创建失败即杀子进程，内核日志管道读线程失败即回收内核，助手 `start` 缺失 `core.log` 用 O_EXCL 创建；补命令超时/非零退出单测。
- P0-007：`core.log`/`error.log` 5MB 截断式轮转（`rotate_log_copy_truncate` 保留 inode，适配 root 常驻 fd），`traffic.log` 32MB 上限，dial-timeout 尾随单次 ≤512KB，移除未监听的逐行 `app.emit("log")`；补截断保留 inode 行为测试。**剩余**：真机长测内存曲线。
- P0-008：`run()` 最先装 panic 钩子，写 `logs/panic.log`（1MB 轮转）与 `error.log` 的 `[PANIC]` 行，不取 Shared 锁。
- P0-009 / P1-004：`apply_selection` 检查每个 `core_api` 结果并记错；`pick_fastest_alive_excluding` 回读确认后才落盘并写 `selectionSource=auto`；新增 `selectionSource=manual` 与「真实链路不在全球智能自动池」时禁止自动切换；真机节点切换/出口核对未做。
- P1-001：`settings` 非对象拒绝、`delete-rule` 空串拒绝、`save-traffic-log` 严格字符串 ≤32MB、`App.vue` 按通道超时表（speedtest 60s/delay 90s/订阅 60–90s/proxy-info 30s/geo-update 60s，其余 20s、state 8s）。**剩余**：写操作幂等/request id/结果对账。
- P1-003：`refresh-sub` 下载期间订阅被删报错不写盘、改名返回当前名；`SubDownloadGuard` 同 URL 并发下载/刷新互斥（第二个报「正在进行中」，Drop 自动释放）；补并发互斥行为测试。**剩余**：`reload_core` 失败时回滚新订阅快照。
- P1-006：`verify_tun_takeover` 在 `ipv6=true` 时同时验证 IPv6 路由走 utun；助手 v4 `start` 用 O_EXCL 创建缺失 `core.log`；真机管理员授权未做。
- P0-003 / P0-010：state revision 与 24/48/72h 长测未做（需用户 Mac）。
- P1-002：真实 Vue runtime 故障注入因缺 `vue`/`@vue/compiler-sfc` 依赖跳过（需 `npm install` 后 `npm run test:render`）。
- 仍未关闭：外部副作用（TUN/系统代理/内核 reload/LaunchAgent）的逆序补偿与恢复记录事务编排（04 文档定义）、启动时未完成事务恢复、IPC 写幂等、`Shared` 领域拆锁、真机与长测验收。

### 2026-12-26 第四批（源码 + 本地单测；真机/长测未做）

- P0-001/P0-003 命令级事务：新增 `MUTATE_OP_LOCK`/`MutateOpGuard`，23 个写命令全局互斥（重复点击立即返回冲突，不交叉执行），23 个读命令不取锁；`dispatch` 在读取 `previous_state` 前取锁并持到失败回滚结束，修复并发写命令时失败回滚误覆盖另一成功命令修改的问题。
- P0-003 并发写盘顺序：后台 `persist_after_unlock` 改为释放 `Shared` 锁后在 `STATE_SAVE_LOCK` 内重取最新内存快照写盘，修复旧快照后写覆盖并发提交（行为测试覆盖）。
- P0-005/P0-008 行为测试：`spawn_supervised_with`（监督重启）、`catch_dispatch_panic`（panic 回滚）、`write_panic_diagnostics`（panic.log/error.log 双写与轮转）、`restore_state_at`（回滚失败不半改内存）均有 Rust 行为测试。
- P1-001：前端写通道超时明确「结果未知、刷新状态核对、不要重复提交」，只读超时提示可重试；Rust 把写互斥冲突归类 `CONFLICT`。
- 验证：`cargo test --offline` 43/43、0 warning；`node --test tests/*.test.mjs` 60 项 / 59 通过 / 0 失败 / 1 跳过。仍未关闭：请求级幂等 ID/自动对账、外部副作用逆序补偿事务与恢复记录、`Shared` 领域拆锁、P0-003 revision 字段、真机与 24–72h 长测、真实 Vue 测试（缺依赖）。

### 2026-12-26 第五/六批（源码 + 本地单测；用户明确本版不做真机与长测）

- P0-003 stateRevision：`state.json` 新增 `stateRevision`（`STATE_REVISION_KEY`/`state_revision_of`/`bump_state_revision`），提交、候选提交、后台落盘、回滚恢复四路径单调递增（回滚取 `max(当前, 目标)+1`，不倒退），旧状态迁移补 0；行为测试 `state_revision_increments_on_candidate_restore_and_background_writes`。
- P0-006 收尾：特权助手命令统一 `run_tun_helper`（`TUN_HELPER_TIMEOUT_SECS = 20` 硬超时，7 处调用点）；`is_own_core_cmdline` PID 复用保护（只认同时含 `mihomo` 与 `VueClashMimoV2`）；行为测试 `timeout_kills_and_reaps_child_then_returns_promptly`、`stale_core_pid_match_only_accepts_own_mihomo`。
- P1-001 请求级幂等：`WRITE_REQUEST_CACHE`/`execute_write_request`（同 requestId 在途返回冲突、完成后重放同一成功或失败结果、5 分钟 TTL、最多 64 条、非法 ID 拒绝）；`bridge` 增加 `request_id: Option<String>`；前端每次写调用生成 requestId，超时（结果未知）后同一 channel+参数重试复用同一 requestId 自动对账；Rust `write_request_replay_is_deduplicated_and_inflight_duplicate_is_rejected` + Node `timed-out write retry reuses the same requestId…`。
- 验证：`cargo test --offline` **47/47、0 warning**；`node --test tests/*.test.mjs` **61 项 / 60 通过 / 0 失败 / 1 跳过**（跳过项仍需 `npm install` 后跑真实 Vue 测试）。
- 未做（用户要求本版不做真机/长测，避免与 Clash Verge 争抢端口）：真机验收、P0-010 24/48/72h 长测、P1-002 真实 Vue 测试（缺依赖）、P2/P3。剩余代码项：`Shared` 单锁按领域拆分（P0-001 剩余）、`app.rs` 按领域拆文件（P3 后置）。


### 2026-12-27 收尾批（源码 + 本地单测；按用户要求不做真机/长测）

- P3 `app.rs` 拆分：`app.rs` 原 6358 行拆为 `app.rs`（import/include 清单/测试）+ `src-tauri/src/app_parts/` 13 个领域文件（base、state_persist、traffic、log_and_threads、config_and_core、proxy_system、node_switch、core_tun、probe_network、ipc_dispatch、hot_update、bridge、lifecycle）。`include!` 同模块展开，展开内容与原文件逐字一致，零可见性/行为变化；测试读取 app.rs 时按 include 展开（unit.test.mjs / fault-isolation.test.mjs）。
- P0-001 锁范围收窄：`state` 通道锁内只取浅字段/脱敏订阅/run 快照/traffic 快照，响应拼装在锁外；`proxies` 与 `select-node` 的静态兜底、`rules-info` 规则展开均在锁内取快照、锁外做 YAML 解析/规则统计。`Shared` 仍是单一 `Mutex<Shared>`（state 为共享整份 JSON，彻底拆锁需改状态模型，本版标为高风险不做）。
- P1-002：`package.json` 增加 devDependency `@vue/compiler-sfc ^3.5.13`，以原 lock 为基础重新生成完整 `package-lock.json`；干净临时目录 `npm ci` 后 `node --test tests/*.test.mjs` 61/61 全过、0 跳过（真实 PageErrorBoundary 渲染故障注入通过）。工程目录不保留 node_modules。
- P2/P3 其余项（YouTube 4K 链路诊断、节点健康分层、globalScript 实证、特权助手权限/升级、诊断包导出、需求↔IPC 对照细化、测试矩阵细化、安全隐私审计）未新增代码/文档：属后置增强或需真机验证，已按清单保留为未关闭项，不宣称完成。
- 验证：`cargo test --offline` 47/47（0 warning）；`node --test` 工程目录 61 项 60 过 1 跳过（缺依赖）；临时目录 `npm ci` 后 61/61。

## 2026-12-27 更新（事务、诊断与脱敏）
- 新增事务编排与恢复记录（`src-tauri/src/app_parts/tx.rs`）：外部副作用操作（开/关系统代理、TUN、设置/端口/自启、内核配置、扩展配置、订阅导入/刷新/删除、内核启动）写入 `transactions.json`；失败逆序补偿并记录结果，补偿不完整/进程中断保留未完成状态，启动自动核对恢复且可在设置页手动重试；未知事务类型不伪装成功。
- 新增诊断与脱敏（`src-tauri/src/app_parts/diagnostics.rs`）：`link-diag`、`node-health`、`helper-integrity`、`global-script-status`、`diagnostics`、`export-diagnostics`；`globalScript` 明确声明当前 mihomo 不执行；诊断包脱敏 URL 路径/查询与 userinfo、Bearer/secret/token/password、邮箱，且不导出订阅 raw/URL 与脚本原文。
- 仍开放（未在无真机环境关闭）：ISO-009 单锁状态模型拆分（高风险结构重构）、`mode`/`select-node`/`select-proxy`/规则类写命令逐条事务化、真机/长测与系统副作用（TUN/路由/LaunchAgent/系统代理）实机验证。

## 2026-12-27 真机验收记录（macOS arm64，Clash Verge 占用期间）
- 环境：主用服务 Wi-Fi（en1），Clash Verge 运行中，Wi-Fi Web/HTTPS/SOCKS 均指向 127.0.0.1:7897 且端口存活。
- 构建与运行：最新源码经 `tauri build --bundles app` 得到 `VueClashMimoV2.app`；真机启动后自动起内核（127.0.0.1:45617，内核常驻、系统代理未开、TUN 未开），Wi-Fi 系统代理保持 7897；SIGTERM 退出清理后进程/内核退出、端口释放、Wi-Fi 代理仍 7897、无终端注入残留。
- 打开系统代理 / TUN：在真实 state.json 与真实网络服务上调用 `dispatch`，`toggle(true)` 与 `tun(true)` 均被互斥保护拒绝（文案指出其他代理软件正在使用系统代理 127.0.0.1:7897，且「本次未改动任何系统代理设置/TUN 与系统代理设置」）；操作前后 Wi-Fi 三项代理完全一致，**未抢/未覆盖 Clash Verge 设置**。`state.systemProxyOwner=other`。均未产生未完成事务（pendingCount=0，recent=1 为 core-start committed）。
- 只读诊断真机结果：`link-diag` 本地 45617 端口、代理 HTTPS（~2.7–3s）、出口 198.2.204.34（San Jose，Ghepler › 美国硅谷8，AS54600）、节点延迟 3/3（约 190–229ms，jitter 21–39ms）、吞吐 unverified（未测速）全部如实分层且不承诺第三方 CDN；`global-script-status` supported/applied=false；`diagnostics` 23705 字节脱敏正常（URL 路径 /<redacted>，无 raw/凭据/邮箱实值）；`export-diagnostics` 写出 0600 文件到 `data_dir/diagnostics/`（24041/25892 字节）。
- `helper-integrity` 真机发现：现有 `/Library/PrivilegedHelperTools/com.guoyuan.vueclashmimo.helper` 为旧的 v1（1308 字节），root 内核副本不存在，`/etc/sudoers.d/vueclashmimo`（90 字节）不是 v4 的 start/stop/status 最小权限规则 → 报告 `installed=true, version=null, upgradeRequired=true, sudoersRuleOk=false`。首次开启 TUN 前需管理员权限重装/校验 v4 助手与内核副本（本次因互斥拒绝未进入该步骤，TUN 真实接管未验证）。
- 真机验收中发现并修复：① `helper_integrity_report` 字段语义反转导致「助手已存在却报未安装」，已修复并加纯函数单测；② `recover_pending_transactions_at` 单测临时路径写真实 `logs/error.log`/`core.log`，已改为仅真实事务文件写日志。修复后 `cargo test` 51/51 + 1 ignored、真机用例通过、`node --test` 61 项 60 过 1 skip。
- 边界：桌面操控缺辅助功能/屏幕录制权限，未做 GUI 点击；未做关闭 Clash Verge 后的系统代理/TUN 成功接管验证；未做 24/48/72h 长测；仍开放项：`Shared` 单锁拆领域锁（高风险重构）、TUN 真实接管与助手 v4 升级真机验证。
