> 历史文档（原为符号链接，2026-12-27 实体化入仓防断链）：文中 V2 名称/端口/目录为当时记录，当前身份与端口以 README 顶部与 docs/engineering/00、02、03 为准。
>
> **2026-12-29 审计口径更新（覆盖下方历史状态）**：
> - P0-001 已推进：`Shared` 已拆 data/runtime/stats/ui 四把领域锁（`lock_data/lock_runtime/lock_stats/lock_ui/lock_bg/lock_recover`，锁序 data→runtime→stats→ui），`app.rs` 业务拆为 `app_parts/` 15 个片段（下方“13 片段/仍是单一 Mutex”为历史状态）。
> - P0-003/P0-004：`mode/select-node/select-proxy/规则类写命令` 已逐条接入 `tx.rs` 事务；2026-12-29 补齐 `mode`（GLOBAL→PROXY）与 `select-proxy`（PROXY→订阅分组）不再静默忽略内核 API 失败；`tun` 分支事务移到助手确认后，授权取消不残留 aborted 记录。
> - P1-006：本机 TUN 助手已升级 v5 并安装 root 内核副本与 sudoers（`/etc/sudoers.d/vueclashmimo-gptv1` 0440，免密 start/stop/status），TUN 实际接管仍待真机验收。
> - P1-007：2026-12-29 日志写入统一 `LOG_WRITE_LOCK` + 整行单次 `write_all`（修复 error.log 并发交错拼行），轮转保留 inode；`diagnostics.rs` 修正 v5 sudoers 误判与 sudoers 文件不可读时误报 upgradeRequired。
> - P1-008：`migrate_state` 不再把用户已选 `global/direct` 重置为 `rule`。
> - P1-001/P0-009：`traffic.rs` 去 `unwrap()`；手动节点（`selectionSource=manual`）不被自动切换覆盖；系统代理开启异步验证失败文案与行为一致。
> - 验证：Rust 72 passed/0 failed/1 ignored；Node 93 pass/0 fail/0 skip（2026-12-29）；未重新打包 .app、未真机长测。

# V1.0 主修复总清单（跨窗口唯一入口）

> 目标：V1.0 能正常安装和日常使用。优先保证系统代理、节点、TUN、mihomo 内核。`app.rs` 业务拆分和一般性美化后置。此清单按当前可恢复源码核对；“已在历史日志记录”不等于当前 ZIP 一定包含该修改。

## 当前恢复基线
- 基线：`VueClashMimoV2-fault-isolation-candidate.zip`（Library 文件，2026-12-25 13:45 左右生成）。
- 本 ZIP 中 `BUG_LOG.md` 包含此前大量真实修复与 macOS 点测记录，尤其系统代理租约、Clash Verge 互斥、看门狗只读、TUN/内核等。
- 本次恢复检查发现：此 ZIP 不含本主清单；且部分最近对话中口头报告的后续改动（例如 `delay_all` 线程创建失败处理、自动切换线程 Builder 处理、退出清理结果回传等）无法在该源码中确认。不能把这些口头报告当作已合入代码。
- 因用户没有更晚 ZIP，本包以这份可访问的完整候选源码为基线；本次只补齐主清单和恢复说明，没有伪称重做/合入那些无法验证的修改。

## P0 — V1.0 核心发布阻断

| ID | 事项 | 当前状态 | 重点文件/入口 |
|---|---|---|---|
| P0-001 | `Shared` 全局 Mutex 粒度、锁内慢操作/IO/系统命令 | 2026-12-26 第一轮：dispatch 17 处 + settings / save_kernel_config / save-global-extend 的状态写盘移出 `Shared` 锁（`commit_state_guard`/`commit_candidate_state`，锁序 STATE_SAVE_LOCK→Shared，乐观等值校验+失败回滚内存）；第三/四轮：后台 5 处写盘改 `persist_after_unlock`，在 `STATE_SAVE_LOCK` 内重新取最新内存快照写盘（修复「先克隆再放锁」被并发提交的旧快照覆盖、丢更新的问题）；新增 `MUTATE_OP_LOCK`/`MutateOpGuard` 让 23 个写命令全局串行（重复点击第二个立即返回「正在进行中」冲突，23 个读命令不取锁）；第六轮：`WRITE_REQUEST_CACHE` + `execute_write_request`（同 requestId 在途返回冲突、完成重放成功/失败结果，5 分钟 TTL/64 条），`bridge` 增加 `request_id: Option<String>`，前端每次写调用生成 requestId、超时后重试复用同一 ID 自动对账；第七轮：锁范围继续收窄（state/proxies/rules-info 锁内仅取快照，脱敏与 YAML 静态解析移到锁外）；app.rs 拆为 app_parts 13 片段；剩余：`Shared` 仍是单一 `Mutex<Shared>`（state 是各业务共享的整份 JSON，拆锁需拆分状态模型，属高风险重构，本版不做） | `src-tauri/src/app.rs` |
| P0-002 | Mutex poisoning 与 `lock().unwrap()` 风险分类 | 2026-12-26 第一轮：`lock_bg` 统一后台/分支取锁（记一次 error.log 后继续）、`dispatch`/`state` 入口保持 fail-closed；守卫 Drop 已改用 `lock_bg`；已补 Rust 行为测试 `poisoned_lock_recovers_and_reports_only_once`（持锁 panic 真注入中毒：恢复读取、只上报一次、底层仍中毒保持 fail-closed） | `src-tauri/src/app.rs`、`runstate.rs`、`config_tx.rs` |
| P0-003 | state 快照并发写入顺序、revision、失败回滚 | 2026-12-26 第四轮：后台落盘改在 `STATE_SAVE_LOCK` 内取最新内存快照（行为测试 `background_persist_uses_fresh_snapshot_under_save_lock` 验证并发提交不被旧快照覆盖）；dispatch 失败统一回滚 `previous_state` 前先取写命令互斥（防把并发成功命令的修改回滚）；`restore_state_at` 行为测试（写盘失败不半改内存）；第五轮：新增 `stateRevision`（`STATE_REVISION_KEY`/`state_revision_of`/`bump_state_revision`），提交、候选提交、后台落盘、回滚恢复四路径单调 +1（回滚取 max+1 不倒退），旧状态迁移补 0；行为测试 `state_revision_increments_on_candidate_restore_and_background_writes`；2026-12-27：新增 `app_parts/tx.rs` 事务编排（`transactions.json` 持久化、逆序补偿含 panic 捕获、`commit/abort/fail`、启动恢复 `recover_pending_transactions` + `tx-status`/`tx-retry`），覆盖 open-proxy/close-proxy/tun-toggle/settings/kernel-config/global-extend/sub-update/core-start/autostart；行为测试 `tx_records_commit_abort_failure_compensation_and_trim`、`tx_recovery_clears_settings_when_core_stopped_and_keeps_unknown_failed` | `tx.rs`、`app.rs` |
| P0-004 | 系统代理/TUN/订阅/内核副作用事务边界与补偿 | 2026-12-26：`set_terminal_env` 写 rc 失败不再假报成功；`refresh-sub` 并发删除竞态已修；`save-global-extend` 回滚改用锁外提交；已补 `commit_candidate_state_checks_expected_and_rolls_back_on_write_failure` 行为测试（过期拒绝/写盘失败回滚）；2026-12-27：外部副作用（TUN/系统代理/reload/LaunchAgent）接入逆序补偿事务与恢复记录（见 `tx.rs`，启动恢复 + 手动重试；未知事务保留不伪装成功）；2026-12-27 补：`mode`/`select-node`/`select-proxy`/`add-rule`/`delete-rule`/`restore-rules`/`switch-sub`/`rename-sub`/`save-sub-profile`/`reorder-subs` 已逐条接入事务；剩余：真机故障注入验证 | `tx.rs`、`app.rs`、`config_tx.rs`、`runstate.rs` |
| P0-005 | 后台线程 panic、创建失败、退出和恢复 | 2026-12-26 第一轮源码完成：命名创建+失败回报、join panic 计入失败、`spawn_supervised` 监督 polling/watchdog 重启、热更新/单实例/信号/启动/关闭/退出清理均有失败日志或降级、release 改 `panic=unwind`；第四轮补行为测试：`supervised_thread_restarts_after_panic_and_stops_when_quitting`（panic 后上报一次 error 级并自动重启、quitting 退出）、`catch_dispatch_panic_returns_error_and_rolls_back_state`；剩余：真机回归、其余失败路径仍缺注入测试 | `app.rs`：`delay_all`、`polling_loop`、`watchdog_loop`、`run` |
| P0-006 | mihomo 普通/root 子进程生命周期、管道、wait、孤儿回收 | 2026-12-27 真机：.app 启动自动起内核、SIGTERM 退出清理后内核/应用进程均退出、45617 释放；2026-12-26 部分：`run_cmd` 默认 10 秒超时（`osascript` 交互命令豁免）、输出读线程创建失败即杀子进程、管道读线程失败即回收内核、助手 start 缺失 core.log 用 O_EXCL 创建；第五轮：特权助手命令统一 `run_tun_helper`（`TUN_HELPER_TIMEOUT_SECS = 20` 硬超时，7 处调用点）；抽出 `is_own_core_cmdline` PID 复用保护并补测试；新增 `timeout_kills_and_reaps_child_then_returns_promptly` 验证超时 kill+wait 回收子进程；剩余：真机回归（用户要求本版不做，避免与 Clash Verge 争抢端口） | `app.rs`、`system_command.rs`、特权助手脚本 |
| P0-007 | 长期运行内存增长与所有容器/缓存/事件监听上限 | 2026-12-26：core/error 日志 5MB 截断式轮转（push_log + polling_loop + error 直接写路径）、traffic.log 32MB 上限、dial-timeout 尾随单次 512KB；第三轮：移除未监听的逐行 `app.emit("log")`（前端 `src/` 无 `window.api.on` 订阅，只轮询 state）；已补截断轮转保留 inode 行为测试；剩余：真机长测内存曲线 | `app.rs`、`main.js`、`App.vue` |
| P0-008 | 崩溃诊断覆盖面 | 2026-12-26 第一轮：`run()` 最先安装 panic hook，直接追加写 `logs/panic.log`（1MB 轮转）与 error.log `[PANIC]` 行，不取 Shared 锁；第四轮：抽 `write_panic_diagnostics(logs_dir,…)` 并补行为测试（panic.log 超 1MB 轮转 .1、error.log `[PANIC]` 行）；SIGKILL/native crash/断电仍不保证可记录（需系统 crash report） | `app.rs`、日志模块 |
| P0-009 | 网络切换、DNS/出口异常、节点失效后的恢复与状态真实性 | 2026-12-26 第一轮：`apply_selection` 检查每个 core_api 结果并记错；自动切换回读确认后才落盘；新增 `selectionSource`（manual 不被自动切换覆盖）；仍缺真机节点切换/出口核对 | `app.rs`、`runstate.rs`、`App.vue` |
| P0-010 | 24/48/72 小时运行资源与稳定性 | 未验收；需要用户 Mac 真机长测（用户已明确本版不做真机/长测，避免与 Clash Verge 争抢端口） | `docs/真机点测清单.md` |

## P1 — 核心功能完整性与故障隔离

| ID | 事项 | 当前状态 | 重点文件/入口 |
|---|---|---|---|
| P1-001 | IPC 输入校验、错误映射、超时“结果未知”、写操作幂等 | 2026-12-26 部分：settings 非对象拒绝、delete-rule 空串拒绝、save-traffic-log 严格字符串+32MB、前端按通道超时（speedtest 60s/delay 90s/订阅 60–90s）；第四轮：写命令全局互斥 `MUTATE_OP_LOCK`（重复点击第二个立即 CONFLICT，不再并发交叉执行）；前端 `ipc-client.js` 新增 `isWriteChannel`/`timeoutError`：写通道超时提示「结果未知，请刷新状态核对，不要立即重复提交」、只读超时提示可重试（Node 测试覆盖）；`classify_error` 将「另一个写操作正在进行中」归 CONFLICT；第六轮：请求级幂等完成——后端 `requestId` 在途拒绝/完成重放（成功与失败都重放，5 分钟 TTL、最多 64 条、非法 ID 拒绝）、`bridge` 增加 `request_id` 参数；前端每次写调用生成 requestId，超时（结果未知）后同 channel+参数重试复用同一 requestId 自动对账，成功后再次提交仍为新 ID；行为测试 Rust `write_request_replay_is_deduplicated_and_inflight_duplicate_is_rejected` + Node `timed-out write retry reuses the same requestId…`；剩余：无已知代码项 | `ipc.rs`、`app.rs`、`ipc-client.js` |
| P1-002 | Vue 启动链、异步初始化、Promise rejection、边界覆盖 | 2026-12-27：devDependencies 补 `@vue/compiler-sfc` 并重建 lock；干净临时目录 `npm ci` 后真实 Vue 渲染故障注入测试 `real PageErrorBoundary contains a child render exception while sibling navigation remains interactive` 通过（Node 61/61 全过、0 跳过）；已补：主入口自检、全局错误浮层、startup/state 失败显式呈现、PageErrorBoundary；仍缺：真机 WKWebView 故障注入 | `main.js`、`App.vue`、`PageErrorBoundary.vue` |
| P1-003 | 订阅下载/解析/刷新并发与回滚 | 2026-12-26 部分：refresh-sub 下载期间订阅被删则报错不写盘、改名用当前名；第三轮：`SubDownloadGuard` 按订阅 URL 做在途互斥（`import-sub`/`refresh-sub` 同 URL 并发第二个直接返回「正在进行中」，失败/panic 自动释放）；第四轮复核：dispatch 统一失败回滚（`previous_state`）已覆盖「reload_core 失败回滚订阅快照」，且写命令全局互斥后不会再回滚并发成功命令；剩余：该回滚路径缺集成/真机验证 | `app.rs`、`SubscriptionsPage.vue`、`config_tx.rs` |
| P1-004 | 节点选择、自动切换、热重载一致性 | 2026-12-26 第一轮：`trigger_node_switch` 命名创建+失败复位；手动选择（manual）与不在「全球智能」自动池时不自动切换；自动切换写入失败/回读不一致不落盘 state；待真机回归 | `app.rs`：`trigger_node_switch`、`pick_fastest_alive_excluding`、`apply_selection` |
| P1-005 | 系统代理租约、主用服务识别、外部代理互斥、看门狗只读 | 历史日志记录实现及真机验证；2026-12-27 真机验收：Clash Verge 占用 127.0.0.1:7897 时 `toggle(true)` 被互斥保护拒绝并记录文案，Wi-Fi 三项代理前后完全一致未被抢；仍需回归，不得改成自动抢占/写代理配置 | `app.rs`：`watchdog_loop`、`set_system_proxy`；`BUG_LOG.md` |
| P1-006 | TUN helper、路由接管/撤销、IPv4/IPv6/VPN 与失败回滚 | 2026-12-26 第一轮：开启 TUN 在 `ipv6=true` 时同时验 IPv6 路由走 utun；助手 start 缺失 core.log 安全创建；2026-12-27 真机：其他代理占用时 `tun(true)` 被互斥保护拒绝且未改动 TUN；发现现有助手为 v1、root 内核副本缺失、sudoers 非最小权限，首次开 TUN 需管理员权限重装 v4；TUN 真实接管仍待管理员授权真机验收 | `app.rs`、helper 脚本、`真机点测清单.md` |
| P1-007 | 日志轮转、并发写、资源上限、诊断脱敏 | 部分已有；需核对所有日志来源与大小限制 | `app.rs`、日志相关模块 |
| P1-008 | state 文件损坏恢复、原子写、备份清理与权限 | 部分已有；并发和失败语义待审 | `state_store.rs`、`app.rs` |
| P1-009 | 热更新服务器/单实例通信/路径安全/资源限制 | 历史日志记录部分实现；需回归 | `app.rs`、`update-check.js`、`tauri.conf.json` |

## P2 — 性能、安全与体验
- P2-001 YouTube 4K 代理链路诊断：代理 HTTPS、出口、持续吞吐、延迟/丢包趋势；不能承诺第三方 CDN 结果。
- P2-002 节点健康分层：配置有效、节点可连接、代理 HTTPS、出口 IP、持续吞吐。
- P2-003 `globalScript` 是否被 mihomo 实际执行尚未证实，不得宣称有效。
- P2-004 特权助手、sudoers、权限、二进制完整性与升级兼容。
- P2-005 用户可读故障状态、日志入口、诊断包和敏感信息脱敏。

P2 实现状态（2026-12-27）：P2-001 `link-diag`、P2-002 `node-health`、P2-003 `global-script-status` + 保存/编辑提示诚实声明、P2-004 `helper-integrity`、P2-005 `diagnostics`/`export-diagnostics` 脱敏诊断包与设置页入口已实现；同日真机验收：`link-diag` 实测分层通过（出口/延迟 3 次/吞吐 unverified）、`global-script-status` supported/applied=false、`diagnostics`/`export-diagnostics` 脱敏与 0600 落盘通过、`helper-integrity` 修正字段反转 bug 后正确报告 installed=true/upgradeRequired=true（v1 旧助手、sudoers 非最小权限、root 内核副本缺失，首次开 TUN 需管理员重装 v4）；`node-health` 真机网络实测与 TUN 真实接管、24/48/72h 长测未在本次执行。

## P3 — 工程资料（核心可用后）
- 功能需求 ↔ 页面/IPC 对照；业务逻辑原理关系图；代码实现映射。
- 单元/集成/故障注入矩阵；源码正则契约测试不能冒充行为测试。
- 安全与隐私审计。
- `app.rs` 业务拆分：2026-12-27 已完成拆分——`app.rs` 仅留 import/include 清单/测试，业务按领域拆到 `src-tauri/src/app_parts/` 13 个片段（`base`/`state_persist`/`traffic`/`log_and_threads`/`config_and_core`/`proxy_system`/`node_switch`/`core_tun`/`probe_network`/`ipc_dispatch`/`hot_update`/`bridge`/`lifecycle`），采用同模块 `include!` 展开保持零可见性/行为变化；后续如需真正 Rust `mod` 隔离再逐域补 `pub(super)`（本版未做）。

## 下一批执行顺序
1. P0-005：先处理 `delay_all` 的线程创建失败、join panic、部分线程失败和结果完整性；再处理 `trigger_node_switch` 的线程创建失败复位。
2. P0-006：继续普通/root 内核停止、wait、管道线程与退出超时链路。
3. P0-001/002：围绕上述核心路径审计锁持有范围和 poisoning。
4. P1-004/005/006：逐项回归节点、系统代理、TUN。
5. P0-007/009/010：长期运行与网络恢复。

## 验收口径
- 源码修改、Node 契约测试、Rust 编译/单测、macOS 真机测试、24/48/72 小时测试必须分别标注。
- 不能把源码检查说成运行时测试；不能把内核端口监听或节点延迟说成代理联网/4K 达标。
- 系统代理只管理本软件租约仍指向本软件的项目；看门狗严格只读，不抢占、不写 Wi-Fi 系统代理、不动 Clash Verge。
- TUN 与系统代理保持独立入口；TUN 必须验证真实路由接管/撤销。
- 只有真实证据支持时才把事项改为完成；真机测试由用户 Mac 执行。
