# ClashMimoV1 代码审计逻辑与排查记录（2026-12-30）

> 范围：`src-tauri/src/**`（`app.rs` + `app_parts/` 15 片段 + 基础模块）、`src/**`（Vue 3 界面）、`tests/*.test.mjs`、运行数据目录 `~/Library/Application Support/VueClashMimoV1/`（`state.json`、`transactions.json`、`logs/core.log`、`logs/error.log`）、`README.md`、`docs/engineering/08/09`。
> 本文回答三个问题：**我扫代码的顺序和逻辑是什么；我拿什么和什么比对；为什么某些写法被判为"不行"**。并附 2026-12-29 审计 9 项修复 + 2026-12-30 接管测试现场发现的第 10 项修复。

---

## 1. 一句话结论

这次审计不是"通读代码找错"，而是**先钉住真机运行事实 → 列出必须成立的不变量 → 用危险模式做候选扫描 → 用七类交叉比对逐条证伪 → 只对能被证据闭环的写法下结论 → 修复后用单测/行为测试/真机日志复核**。

- 2026-12-29 审计：修 9 项（日志并发拼行、v5 sudoers 误判、sudoers 不可读误报、state 迁移覆盖 mode、异步验证文案与手动节点保护、轮询谎报重启、TUN 取消残留事务、写命令吞内核 API 失败、traffic `unwrap()`）。
- 2026-12-30 接管测试现场：系统代理**接管动作成功**（三协议指向 `127.0.0.1:47617`、`open-proxy` 事务 4 步全 ok 并 committed），但**端到端真流量验证失败**——外部订阅 39 个节点 8 秒超时全部 503/504，0 个可用；同时抓到第 10 个代码 bug：自动切换候选过滤漏掉 `COMPATIBLE` 等内置伪节点，把内置项当成了"最快存活节点"。
- 当前测试基线：Rust `73 passed / 0 failed / 1 ignored`；Node `93 pass / 0 fail / 0 skip`。

---

## 2. 我扫代码的逻辑

### 2.1 第一步：先钉"现在的事实"，不先信历史文档

历史文档和口头记录经常互相矛盾（例如 README 旧条目写"点 X 也退出"、`docs/engineering/08/09` 还写着 V2 名称与旧端口）。所以顺序是：

1. **运行态事实**：进程（`pgrep -fl clash|verge|mihomo`）、监听端口（`nc -z 127.0.0.1 <port>`，注意 root 进程的端口用 `lsof` 看不到，要用 `nc`/`netstat`）、系统代理（`scutil --proxy`、`networksetup -getwebproxy Wi-Fi`）、路由/DNS（按需）。
2. **数据目录事实**：`state.json` 关键字段（`mode`、`selectedGroup/Node`、`selectionSource`、`stateRevision`、`subscriptions[].urlEnc`）、`transactions.json` 条数与状态分布、`logs/core.log` 最近时间线、`logs/error.log` 字节数/mtime/哈希。
3. **代码身份事实**：当前 commit、构建产物时间、`Info.plist` 版本与 identifier、helper/kernel 是否 v5、sudoers 权限（`ls -l`、`id -Gn`、能否 `cat`）。

> 这样做的原因：审计里最容易犯的错是"拿旧文档当规格、拿旧日志当现状"。先把现状钉死，后面每一条判断都有基准。

### 2.2 第二步：列出必须成立的不变量（而不是"看风格顺不顺眼"）

| 编号 | 不变量 | 检查什么 |
|---|---|---|
| I1 | **状态真实性** | UI/state 只能反映真实副作用结果；写系统代理/内核选择后必须回读确认，不能"请求发出就当成功" |
| I2 | **副作用原子性** | 系统代理、TUN、内核启动、配置切换必须有事务、补偿、失败回滚、遗留可恢复；不能在无副作用时留下 pending/aborted |
| I3 | **并发与锁安全** | 共享状态、日志文件、状态落盘的读写要么整行/原子，要么有明确锁序；慢 IO/系统命令不持核心锁 |
| I4 | **幂等与重入** | 重复点击、超时重试、双启动、启动恢复都不会产生重复副作用或假状态 |
| I5 | **资源生命周期** | 线程/子进程/端口/句柄有上限、可退出、panic 不泄漏；退出清理可核对 |
| I6 | **安全边界** | helper/sudoers 最小权限、热更新签名与白名单、密钥/订阅 raw 不泄露 |
| I7 | **口径一致** | 日志不撒谎、前后端文案一致、文档与当前行为一致、测试断言与实现一致 |

后面所有"不行"的判断，都是落到这七条之一（或几条）上。

### 2.3 第三步：机械扫描只负责"生成候选"，不负责下结论

扫描用的是固定危险模式清单（`grep -rnE`），每条命中都要读上下文 30~80 行再判：

```bash
# 可能 panic
grep -rnE "\.unwrap\(\)|\.expect\(|panic!|unreachable!" src-tauri/src
# 吞错：可能假成功
grep -rnE "let _ =|if let Ok\(|\.ok\(\)\s*;|unwrap_or_default\(\)" src-tauri/src
# 锁与并发
grep -rnE "lock\(\)|Mutex<|RwLock<|writeln!|write!|write_all|O_APPEND" src-tauri/src
# 外部副作用与子进程
grep -rnE "Command::new|networksetup|osascript|sudo|spawn\(|spawn_named|tx_begin|tx_fail|tx_commit" src-tauri/src
# 死代码/调试残留
grep -rnE "TODO|FIXME|todo!\(|console\.log|debugger|v-if=\"false\"" src src-tauri/src
```

扫描命中只是"疑似"，典型会被降级或排除的情况：`unwrap_or_default()` 在"读不到就按空处理且后续有校验"的路径可接受（但 sudoers 那次不可接受，见 §4.2）；`let _ =` 对 `kill` 之类的清理动作可接受，对"改变流量走向的 PUT"不可接受（见 §3-8）。

### 2.4 第四步：七类交叉比对（真正抓出问题的地方）

| 比对 | 做法 | 本轮实例 | 能抓什么 |
|---|---|---|---|
| **A. 前端 ↔ 后端契约** | 对 `App.vue` 的 optimistic 字段（`running/proxyDesired/effectiveProxy/proxyState/tun`）与 Rust `dispatch` 返回、错误文案、`tests/unit.test.mjs` 断言逐字对齐 | `verify_current_node_or_switch` 返回"未接管系统代理，原代理设置保留"，但 `start_all` 已经先写系统代理并回读成功 → 日志自相矛盾 | 文案撒谎、状态机与实际副作用不一致、测试断言过时 |
| **B. 代码 ↔ 运行日志** | 从日志异常倒推写路径；对比同文件相邻行时间戳毫秒级顺序 | `error.log` 出现 `ts+00:00ts+00:00 [error] [error]` → 定位到 `writeln!` 被拆成多次写且多线程并发 | 并发交错、时序竞态、假重启日志、真实失败路径 |
| **C. 代码 ↔ 真机权限/环境** | 用真机 `ls -l`/`id`/`sudo -n` 验证代码假设是否成立 | `/etc/sudoers.d/vueclashmimo-gptv1` 是 `0440 root:wheel`，当前用户 `id -Gn` 不在 wheel，`cat` 被拒 → `read_to_string(...).unwrap_or_default()` 必然把空串判为"规则非法" | 开发机/CI 能过、真机必挂的环境差 |
| **D. 写入点 ↔ 回读/读取点** | 每个副作用后找"回读确认"；每个 `PUT /proxies` 检查返回值是否被用 | `mode` 分支 `let _ = PUT /proxies/GLOBAL`、`select-proxy` 分支 `let _ = PUT /proxies/PROXY`，失败后界面已变但流量还走旧链路 | 假成功、半提交、事务边界缺失 |
| **E. 时序/状态机推演** | 画出多线程与事件顺序（`CloseRequested`/`ExitRequested`/`RunEvent::Exit`；`claim_start` 与 `polling_loop`；`TxRun::drop`） | `tun` 分支先 `tx_begin` 再 `ensure_tun_helper`，用户点取消 `?` 提前返回 → `Drop` 留下 `aborted` 事务 | 取消/失败路径的残留、死锁、竞态 |
| **F. 历史缺陷模式 ↔ 当前代码** | 拿 `BUG_LOG.md` 修过的同类坑去全仓搜"别处是否复发" | 修过"手动选节点不被自动切换覆盖"，于是回头检查 `verify_current_node_or_switch` 的新自动换节点路径是否也尊重 `selectionSource=manual`；修过日志轮转保 inode，于是检查新直写点是否走统一锁 | 同型 bug 的遗漏分支 |
| **G. 测试 ↔ 实现 ↔ 文档** | 断言字符串/测试名是否仍对应真实实现；README/docs 的"当前状态"是否已被后来提交覆盖 | `tests/unit.test.mjs` 的静态正则断言与 `app.rs` 源码逐条核对；`docs/engineering/08/09` 顶部补"历史口径"注释；README 冲突处以顶部当前状态为准 | 测试假绿、文档误导、发布说明错误 |

### 2.5 判定"这么写不行"的四把尺子

1. **会不会产生假成功/假状态？**（吞错、无回读、文案与行为相反）
2. **在并发、失败、取消、真机权限下是否必现或高风险？**（只在理想路径成立就不算可靠）
3. **是否与已声明的不变量/文案/文档相冲突？**（界面说关了、系统代理还指着；日志说未接管、实际已写入）
4. **是否有可复现证据？**（真机日志时间戳、`scutil`/`ls -l` 输出、单测能构造的行为测试）

只有第 4 条拿到证据（或能写出会失败的测试）才升级为"要修的 bug"；否则只记为"待验证/风险观察"，不凭感觉下结论。

### 2.6 修复与回归闭环

最小改动 → 保留 `.bak-日期-关键词` 备份 → 加行为测试（并发写、权限分支、回读校验）→ 跑 Rust + Node 全量 → 有条件就真机复核日志 → 更新 `README.md`/`BUG_LOG.md`（带日期与标签）→ 提交并推送。

---

## 3. 本轮发现的问题清单：旧写法为什么不行

| # | 位置 | 旧写法（问题代码） | 为什么不行（落到不变量） | 修复 |
|---|---|---|---|---|
| 1 | `log_and_threads.rs` / `bridge.rs` 等 | `writeln!(fh, "{} [error] {}", ts, line)` 直接写，各调用点无互斥 | `writeln!` 可能拆成多次 `write`，多线程（bridge FORBIDDEN、client-error、panic 钩子）并发交错成 `ts+00:00ts+00:00 [error] [error]`（I3，真机 12-27 02:42 实证） | `LOG_WRITE_LOCK` + 整行拼好后单次 `write_all`；轮转在锁内保留 inode；panic 钩子用 `try_lock` 防死锁 |
| 2 | `diagnostics.rs::sudoers_rule_ok` | 每行都要求包含 `NOPASSWD:` | v5 安装脚本写入的 `Defaults!<helper> env_reset, !setenv, secure_path=...` 不含 `NOPASSWD:`，被直接判非法 → 真机恒报 `upgradeRequired`（I6/I7） | 识别并严格校验仅绑定本 helper 的 `Defaults!` 行；拒绝 `Defaults!ALL` 与白名单外选项；其余行仍要求恰好 start/stop/status 三条 NOPASSWD |
| 3 | `diagnostics.rs::helper_integrity_report` | `read_to_string(sudoers).unwrap_or_default()`，空串送入校验 | 真机 sudoers 是 `0440 root:wheel` 且当前用户不在 wheel，必读不到 → 空串被判非法、恒报 `upgradeRequired`（I1/I7） | 读得到按内容严格校验，读不到则以 v5 helper `sudo -n status` 成功为可用性依据；报告新增 `sudoersFileReadable` 说明未直读校验 |
| 4 | `state_persist.rs::migrate_state` | `ruleDefaultApplied != Some(true)` 时无条件 `insert("mode","rule")` | 把旧状态里用户明确选的 `global`/`direct` 在升级首启重置为 `rule`（I1，覆盖用户意图） | 仅 `mode` 缺失/非法时回落 `rule`，合法值保留，仍补 `ruleDefaultApplied=true` |
| 5 | `core_tun.rs::verify_current_node_or_switch` / `start_all` | 失败返回「…未接管系统代理，原代理设置保留」；自动换节点不看 `selectionSource` | `start_all` 先写系统代理并回读成功、提交事务，异步验证失败时日志出现「已开启…未接管」自相矛盾；且会覆盖用户手动选择的节点（I1/I7） | 文案改「当前节点真流量不通且无可用节点可切换」；`manual` 时不自动切换只提示 |
| 6 | `core_tun.rs::polling_loop` | `ensure_core` 返回 `Ok(_)` 一律记「内核不在…自动拉起」+「内核已自动重启」 | 另一个启动流程已拉起内核时 `ensure_core` 返回 `Ok("内核已在运行")`，轮询仍谎报重启（I7，真机 0.2s 内先后日志实证） | 区分 `Ok("内核已在运行")` 记「由其他启动流程拉起，确认运行中」与真实重启（注：12-30 启动日志仍见一次误报，见 §5.5） |
| 7 | `ipc_dispatch.rs` 的 `tun` 分支 | 先 `tx_begin("tun-toggle")`，后 `ensure_tun_helper` | 用户点取消/授权失败时 `?` 提前返回，`TxRun::Drop` 留下 `aborted` 记录，下次启动被当成未完成事务恢复（I2/I4） | `tx_begin` 移到 `ensure_tun_helper` 确认成功之后 |
| 8 | `ipc_dispatch.rs` 的 `mode` / `select-proxy` 分支 | `let _ = core_api("PUT", ...)` | 内核 API 失败被吞：界面显示模式/分组已改，实际流量仍走旧链路，假成功（I1/D 比对） | 失败记 `tx.step(false)` 并 `tx_fail_and_rollback(..., true)` 回滚；成功记 step |
| 9 | `traffic.rs` | `record_traffic_sample`（2 处）、`traffic_snapshot`（1 处）直接 `unwrap()` | `traffic` 字段缺失时后台线程/查询 panic，可能拖垮采样（I5） | 改 `match`/`let-else`，缺失时安全返回默认快照 |
| 10 | `node_switch.rs::pick_fastest_alive_excluding`（12-30 新增） | 候选过滤只排除 `["DIRECT","REJECT","GLOBAL","PROXY"]` | 漏掉 Mihomo 内置伪节点 `COMPATIBLE`/`PASS`/`PASS-RULE`/`REJECT-DROP`；真实节点全部超时时 `COMPATIBLE` 延迟测试 78ms 被当成唯一活节点，随后必然找不到包含它的订阅分组 → 日志误导「找不到包含候选节点的订阅分组」（I1） | 新增 `base.rs::is_builtin_proxy_name` 统一排除 8 个内置/别名；新增 Rust 单测 `builtin_proxy_names_excluded_from_switch_candidates` |

对应测试：Rust 新增 `append_log_line_writes_whole_lines_under_concurrency`、`migrate_state_keeps_explicit_mode_and_sets_rule_default_flag`、v5 Defaults 合法/`Defaults!ALL` 拒绝/白名单外选项拒绝/空内容拒绝、`builtin_proxy_names_excluded_from_switch_candidates` 等；Node 更新异步验证文案断言并断言旧文案不存在。

---

## 4. 三个完整排查示例（看"怎么比对、怎么推"

### 4.1 例一：`error.log` 两条日志拼成一行乱码

- **现象（日志比对 B）**：`error.log` 出现 `2026-12-27T...ts+00:00ts+00:00 [error] [error] level=...`。
- **倒推写路径**：搜 `error.log` 所有写入点：`append_error_log`、`bridge::append_error_log_direct`、`state_persist::log_state_persist_error`、panic 钩子、config 直写。
- **为什么不行的推理链**：
  1. `writeln!(fh, "{} [error] {}", ts, line)` 在标准库里可能分多次 `write`（格式化片段+换行）；
  2. 这些调用发生在不同线程（命令桥、界面 client-error、panic 钩子、状态锁告警）；
  3. 两个线程交错写 → 两条日志前缀粘连，事后无法按行解析，排障时证据本身被污染（违反 I3/I7）。
- **修复选择**：为什么不直接 `O_APPEND` 小写就行？因为还需要 5MB 轮转（复制+截断）且要保 inode（root 内核持有 `core.log` 的 fd）；复制/截断与写入必须同一把锁串行，否则轮转时可能截掉别的线程刚写的半行。最终：`LOG_WRITE_LOCK` + 整行拼接后单次 `write_all`；轮转也在锁内；panic 钩子 `try_lock`（若 panic 时锁被持有，宁可少写一行也不能死锁）。
- **验证**：并发测试用多线程同时写整行，断言每行完整且可解析。

### 4.2 例二：真机 `helper-integrity` 恒报 `upgradeRequired`

- **现象（真机输出 vs 代码比对 C）**：v5 helper 已装、`sudo -n helper status` 正常，但诊断仍报 sudoers 规则不合法。
- **读代码**：`sudoers_rule_ok` 逐行要求 `NOPASSWD:` → `Defaults!<helper> ...` 行被判 false。
- **再比对真机权限**：`ls -l /etc/sudoers.d/vueclashmimo-gptv1` → `-r--r----- root wheel`；`id -Gn` 当前用户不在 wheel；`cat` Permission denied。`read_to_string(...).unwrap_or_default()` 把"读不到"变成 `""`，`sudoers_rule_ok("")` 自然 false → 恒报升级。
- **为什么不行的推理链**：代码把"内容校验"当成唯一证据，但真机环境根本不给你读内容的权限；"读不到"被折叠成"内容非法"，结论就与真实可用性相反（违反 I1/I7）。
- **修复**：读得到→严格校验内容（并接受/校验 `Defaults!` 行）；读不到→用 `sudo -n helper status` 的真实结果做可用性判定，并在报告里标注 `sudoersFileReadable=false`，不假装自己读过内容。
- **验证**：补 diagnostics 用例覆盖合法 `Defaults!`、`Defaults!ALL`、白名单外选项、空内容。

### 4.3 例三：本次接管测试现场抓到的 `COMPATIBLE` 候选 bug

- **现象（日志比对 B）**：开系统代理后日志依次出现：
  - `接管前验证：当前节点 [Ghepler] 美国洛杉矶2 真流量不通（HTTP 502），换活节点再验`
  - `节点 dial 超时：当前内核链路（[Ghepler] 美国洛杉矶2）不在「全球智能」自动池，未自动切换`
  - `自动切换失败：在 /proxies 里找不到包含候选节点的订阅分组，未切换也未改写 state`
- **读代码**：`pick_fastest_alive_excluding` 从 `/proxies` 取所有"没有 `all` 字段"的条目当候选，过滤名单只有 `DIRECT/REJECT/GLOBAL/PROXY`；测速后按 `is_us_node` 优先、延迟次之排序取第一。
- **复现比对（运行态 ↔ 代码）**：用 controller API 对 43 个"无 `all`"条目逐个打 `/proxies/<name>/delay?timeout=3000`：
  - 39 个真实订阅节点：全部 503/504（8 秒超时、两个检测 URL 复核仍 0 活）；
  - `COMPATIBLE`：78ms，唯一"存活"；
  - `PASS/PASS-RULE/REJECT-DROP` 等内置项也在候选里。
- **为什么不行的推理链**：
  1. `COMPATIBLE` 是 Mihomo 的兼容别名（不是真实出口），延迟测试能返回数值；
  2. 它不在任何订阅分组（如 `Ghepler`）的成员列表里，之后的"找订阅分组"必然落空；
  3. 于是唯一候选用在一个不可能被选中的名字上，既浪费一次自动切换机会，又输出误导排障方向的错误日志；
  4. 即使真实节点只是部分可用，若没有美国节点存活或 `COMPATIBLE` 延迟更低，也可能抢占候选。
- **修复**：`is_builtin_proxy_name` 统一排除 `DIRECT/REJECT/REJECT-DROP/PASS/PASS-RULE/COMPATIBLE/GLOBAL/PROXY`，并加单测。
- **同时区分环境问题**：修完后真流量仍会失败，因为 39 个订阅节点当前确实全部不可用（节点侧 503/504），这不是接管逻辑失败。**代码 bug 与外部故障要分开下结论**，不能把节点全挂误报成"修好了接管"或"接管代码全错"。

---

## 5. 关闭 Clash Verge 后的接管测试（2026-12-30 20:16–20:20）

### 5.1 前置条件（证明不是 Verge 在顶着）

| 项 | 结果 |
|---|---|
| Clash Verge 主进程 `19821` | 已退出（AppleScript `quit` 被 macOS 拒绝 `-10004`，改向主进程发 `SIGTERM`；随后其 `verge-mihomo 19852` 也消失） |
| root 服务 `clash-verge-service 634` | 仍在（launchd 常驻服务，空闲，不占端口） |
| 7897 端口 | `nc -z 127.0.0.1 7897` → closed（`netstat` 仅见关闭后的 TIME_WAIT） |
| 系统代理 | `scutil --proxy` HTTP/HTTPS/SOCKS Enable 全 0 |
| 47617/19092/47639 | 全 closed |
| 基线 `error.log` | 10273 字节，mtime 2026-12-27 20:41:07，SHA-256 `a966dbdf…f5493` |
| 基线 `transactions.json` | 40 条，全部 committed |

### 5.2 启动与接管动作

| 步骤 | 证据 |
|---|---|
| 启动桌面 v1.0.0 `.app` | App pid 36982；root 内核 pid 37135（`…/gptv1.kernel -d …/VueClashMimoV1/mihomo`）；47617/19092/47639 监听 |
| 点击首页「系统代理」开关 | `scutil --proxy`：HTTP/HTTPS/SOCKS `Enable=1`，`Proxy=127.0.0.1`，`Port=47617`；Wi-Fi 服务写入；终端注入完成 |
| 事务记录 | `tx-1798633019987-1 open-proxy committed`，4 步全 `ok=true`（确认内核/写系统代理并回读/写终端注入/置 Active） |
| 关闭开关 | `scutil --proxy` 三协议 Enable=0、`networksetup -getwebproxy Wi-Fi` → `Enabled: No`；`tx-1798633131443-2 close-proxy committed` |
| Cmd+Q 退出 | 日志链 `收到 RunEvent::Exit → 退出清理入口 → 退出清理开始 → 退出还原终端注入 → 退出清理结束`；V1 App/root 内核消失，三端口全关，系统代理保持 0 |

### 5.3 端到端真流量：未通过，原因是外部节点全灭

| 检查 | 结果 |
|---|---|
| 异步真流量验证 | 当前节点 `[Ghepler] 美国洛杉矶2` 查 IP 得 `HTTP 502`；随后尝试换活节点失败 |
| 全量节点测速（controller `/proxies/<name>/delay`，8s 超时，两个 URL） | 39 个订阅节点：第一轮 36×503 + 3×504；第二轮 33×503 + 6×504；**存活 0** |
| 唯一"存活"项 | 内置 `COMPATIBLE`（78ms）——非真实节点，见 §3-10 |
| 直连/规则 | `curl https://www.baidu.com` 直连 200；经 47617 访问 baidu 200（规则命中直连），访问 google 走节点超时 |

**判定**：操作系统层面的"接管"（Verge 不在、端口空闲、V1 成功写入并回读系统代理、事务提交、退出清理）通过；"通过 V1 节点出网"这一端到端验收因订阅节点全部不可用而未通过，责任边界在外部节点，不在接管代码。本次新增的代码 bug 已修。

### 5.4 日志/错误变化

- `error.log` 由 10273 → 10646 字节（20:17:09），新增 2 行，均为本次真流量验证失败的真实错误（已如实记录，非乱码/非旧 bug 复发）：
  - `自动切换失败：在 /proxies 里找不到包含候选节点的订阅分组，未切换也未改写 state`（即 §3-10 bug）
  - `系统代理已开启但真流量验证失败：当前节点真流量不通且无可用节点可切换（开关保持开启，可手动换节点或关闭）`
- `transactions.json` 最终仍 40 条、全部 committed、0 pending（含 open-proxy、close-proxy、退出时 close-proxy）。

### 5.5 附带观察（未改代码，留作后续）

- 启动日志出现一次异常顺序：`20:16:42.332 内核已以管理员权限常驻启动 pid=37135` → `20:16:42.476 内核不在（常驻模式），自动拉起内核` → `20:16:42.476 内核已自动重启`；实际 pid 仍只有一个 37135，并未真正重启。说明 §3-6 的日志判据在本次启动时序下仍进了"真实重启"分支（返回消息非 `内核已在运行` 或状态瞬时不一致）。这是**日志口径瑕疵、非功能性故障**，建议后续统一按"调用前后 pid 是否变化"判定是否重启。
- 测试用临时截图 `/tmp/v1-home.png` 已删除；测试期间未改动 Clash Verge 配置。

---

## 6. 没覆盖到的 / 已知边界

- 没有做 24/48/72h 长测与内存曲线；没有做 WKWebView 真机故障注入。
- 没有对全部 IPC 做故障注入（只对日志并发、迁移、sudoers 判定、候选过滤等补了行为/纯函数测试）。
- 12-30 的代码修复（`is_builtin_proxy_name`）**尚未重新打包进桌面 `.app` 和 DMG**；桌面 v1.0.0 二进制仍是旧过滤。接管测试使用的是已发布的 v1.0.0 二进制。
- Apple 开发者签名与公证仍未做（当前 ad-hoc 签名）。

---

## 7. 下次审计可直接照跑的清单

```bash
# 1) 先看运行态
pgrep -fl -i "clash|verge|mihomo"
for p in 7897 47617 19092 47639; do nc -z -w1 127.0.0.1 $p && echo "$p OPEN" || echo "$p closed"; done
scutil --proxy | grep -E "Enable|Proxy|Port"
networksetup -getwebproxy Wi-Fi
tail -n 30 ~/Library/Application\ Support/VueClashMimoV1/logs/core.log
stat -f "%z %Sm" ~/Library/Application\ Support/VueClashMimoV1/logs/error.log
# 2) 数据事实
node -e '...transactions.json 统计状态...'
# 3) 危险模式候选
grep -rnE "\.unwrap\(\)|\.expect\(|let _ =|if let Ok\(|writeln!|tx_begin|Command::new" src-tauri/src
# 4) 测试
cd ~/Desktop/ClashMimoV1 && cargo test --offline --manifest-path src-tauri/Cargo.toml --lib && node --test tests/*.test.mjs
```

审计时逐项过：不变量 I1–I7；比对 A–G；新写的外部副作用是否有回读；新加的过滤/白名单是否漏内置项；新写的日志是否会撒谎；文档顶部是否已更新为当前口径。

---

## 8. 2026-12-30 晚补充：300G 流量用尽复盘 —— 代码还不能算「没问题」

> 触发：用户指出「V1 节点失败，流量完了。300G」。补查后确认节点全挂的直接原因是订阅配额耗尽（节点上游返回 `err code: 403`），同时暴露了 V1 在配额耗尽场景下缺少识别与提示，并且上一轮的启动日志误报仍未修。

### 8.1 事实链（先看数，再下结论）

| 项 | 值 | 来源 |
|---|---|---|
| 订阅总量 | 322,122,547,200 B = 300 GiB | `state.json` 订阅 `Ghepler`（12/29 20:23:30 刷新） |
| 已用 | 314,056,580,056 B = 292.5 GiB（97.5%） | 同上（`downloadBytes`；`upload=0`） |
| 快照剩余 | 8,065,967,144 B = 7.51 GiB | 同上 |
| 到期 | 2027-06-22 | 同上 |
| V1 12-29 20:23 之后账本 | 约 1.63 GiB（21:00 时段 1.56 GB 为主） | `logs/traffic.log` |
| V1 全期账本 | 约 1.94 GiB（12-27 39 MB + 12-29 1.83 GB + 12-30 70 MB） | `traffic-stats.json` |
| V1 自动行为核查 | 无自动 `speedtest` 调用（前端无入口、日志无记录）；自动验证只访问 ip-api/ipinfo/ipify；内核健康检查 gstatic/300s | 代码 + `logs/core.log` |
| 节点失败形态 | `can not connect remote err code: 403`（mihomo dial 行） | `logs/core.log` 20:17–20:18 |
| V1 当时给出的反馈 | 「真流量不通（HTTP 502）」「找不到包含候选节点的订阅分组」「无可用节点可切换」 | `logs/core.log` + `error.log` |

**结论**：300G 不是 V1 自动逻辑烧掉的（V1 自己的账本只有约 1.94 GiB，且 12-29 20:23 前余额已只剩 7.51 GiB）；但 V1 在 12-29 21:00 前后确实通过了约 1.6 GiB 真实代理流量（当时系统代理在线，可能来自浏览器/系统后台/用户使用），并且**配额耗尽后 V1 的分诊与提示是错的**——把上游 403 当成普通超时/无节点可换，还继续触发全量测速与自动换节点。这是功能缺口，不能说「代码没问题」。

### 8.2 本轮新发现的缺陷与修复

| # | 缺陷 | 旧写法为什么不行 | 修复 |
|---|---|---|---|
| 11 | 配额耗尽（上游 403）被误判为节点超时/全挂 | `maybe_switch_on_timeout` 只匹配 `timeout/deadline exceeded`；403 行直接忽略，输出全是「无可用节点/找不到分组」；`trigger_node_switch` 还在 30 秒冷却后反复全量测速；`proxy_info` 只报「HTTP 502」 | `StatsDomain.quota_403_at` + `is_quota_exhausted_line`/`note_quota_exhausted`/`quota_blocked_recent`：识别 `dial PROXY/GLOBAL ... err code: 403` 或中文流量用尽/到期；10 分钟内提示一次并暂停自动换节点；`verify_current_node_or_switch`、`proxy_info` 输出「订阅流量可能已用尽或已到期（节点返回 403）…」 |
| 12 | 启动日志 0.14s 后误报「自动拉起/自动重启」 | `polling_loop` 只把 `Ok("内核已在运行")` 当作别人拉起的证明，但启动线程走 v5 助手成功返回的是 `Ok("内核已启动")`，仍落进 `Ok(_)` 分支，把同一 pid 37135 报成重启 | `same_core_pid_after_ensure(pid_before, pid_after)`：`ensure_core` 前后记录 `core_pid`，非 0 且相同则记「内核已由其他启动流程拉起，确认运行中」；只有 pid 变化/从 0 拉起才记自动重启 |

单测：`quota_403_line_detection_and_pid_restart_classification`（Rust 74 passed / 0 failed / 1 ignored）；Node 93 pass / 0 fail。版本升 `1.0.1` 重新打包（取代第 6 节「未重新打包」的状态）。

### 8.3 仍然存在的限制 / 待验证

1. **额度快照会过期**：订阅用量只在刷新订阅成功时更新；配额用尽后服务商可能直接拒绝刷新（HTTP 403），订阅页仍显示 12-29 快照的「剩余 7.5 GiB」，不会自动跳成「已用尽」。当前靠查 IP/开代理失败提示兜底。
2. **403 识别是文本匹配**：目前按 mihomo `dial PROXY ... err code: 403` 与中文「流量已用尽/到期」匹配；服务商换成 402/429 或改文案就识别不到，需要同步扩展。
3. **无法做端到端复核**：配额充值/重置前，所有订阅节点 403，无法验证「通过 V1 真流量出网」。12-29 21:00 之前的通过记录（出口 IP 107.167.18.116）不能替代当前版本回归。
4. **长期项未做**：24/48/72h 长测、内存/泄漏曲线、Dock 右键退出单点、Apple Developer ID 签名+公证。
5. **审计盲区反思**：上一轮 10 个 bug 都集中在「代码内部自洽性」（锁、日志、事务、过滤），没有按「外部依赖状态机」枚举场景（订阅正常/到期/流量用尽/IP 被封/节点 403/服务商 5xx），也没有把「配额用尽」列入不变量检查表——这是这次误判「节点全挂是外部环境原因」的根因。后续审计清单加一条：**对每个外部失败码（401/402/403/429/5xx/超时）写出系统应有的用户可见行为并验证**。

### 8.4 真机二次复盘（21:11，v1.0.1 实测）：真实信号不是只有 403

**现场证据**（v1.0.1 启动后看到的 20:48 数据）：

- `state.json`：订阅 `Ghepler` 只有 1 个节点，`used=322,655,564,960`、`total=322,122,547,200`、`remaining=0`，更新时间 2026/12/30 20:48:06。
- `mihomo/config.yaml`：`- name: '[Ghepler] 流量已用完'`、`server: 127.0.0.1`、`port: 1` —— 服务商在配额用尽后下发的不是 403，而是一个**占位节点**。
- `core.log`：`dial PROXY ... --> ipinfo.io:80 error: 127.0.0.1:1 connect error: connection refused`，没有 `err code: 403`。
- v1.0.1 表现：`查代理IP失败：HTTP 502（已触发自动换节点，30 秒冷却）`、`节点超时且无可用节点可切换`、`恢复节点选择：分组 Ghepler 里已没有节点 [Ghepler] 美国洛杉矶2`。

**为什么旧修复不够**：v1.0.1 的 `is_quota_exhausted_line` 只在 mihomo 日志里找 `err code: 403` / 中文「流量已用尽」字样，而真实链路在「订阅已刷新」这一刻就已经能看出用尽（占位节点名 + 用量头归零），根本走不到 403。**教训**：错误处理不能只盯传输层错误码，订阅数据本身的状态字段和节点列表形状也是信号。

**v1.0.2 修复**：

1. `base.rs::is_quota_placeholder_name`：识别占位节点名（流量已用完/用尽/用完/耗尽/不足、已到期/已过期、expired 等）；`StatsDomain` 增 `quota_exhausted`。
2. `probe_network.rs::quota_state_from_sub(proxies, usage, now)`：① 节点全为占位名；② `total>0 && used>=total`；③ `expireAt` 已过。命中即写入订阅 `quotaExhausted=true`、`quotaNotice`，刷新订阅时重新计算（充值后自动清除）。
3. `node_switch.rs::recompute_quota_state_from_state`：启动、导入、刷新、切换、删除订阅后同步全局配额态；`quota_blocked_recent` 在 `quota_exhausted` 为真时持续返回 true，`trigger_node_switch` / 查 IP / 接管验证全部暂停自动换节点；`pick_fastest_alive_excluding` 排除占位节点。
4. `SubscriptionsPage.vue`：剩余显示「流量已用尽」并用尽时显示红色状态行。

**真机验证（21:11–21:12，桌面 v1.0.2）**：刷新订阅后 `state.json` 写入 `quotaExhausted=true`、界面红字「订阅流量已用尽或已到期：已用 300.50 GB / 总量 300.00 GB；已暂停自动换节点，请到订阅站续费/重置流量」；查 IP 失败日志变为「查代理IP失败：HTTP 502（订阅流量可能已用尽或已到期…）（已暂停自动换节点）」，不再出现「已触发自动换节点」与「节点超时且无可用节点」；Cmd+Q 退出清理正常，事务 40 条全 committed。Rust 75/0/1、Node 93/0。

**审计清单再补一条**：对「订阅数据形状变化」也要建模——占位节点、空节点列表、节点指向回环地址（127.0.0.1:1）都可能是服务商的状态表达，而不是普通节点。

### 8.5 v1.0.3 续修（2026-12-31 01:28）：查 IP 失败后旧 IP 冒充当次结果

**现象**：v1.0.2 首页「代理 IP」卡片在查询失败时，只要之前成功查到过 IP，仍然显示旧 IP；`ipError` 虽然有值，但模板 `v-if="!ipInfo?.ip && ipError"` 只在没有 IP 时渲染，用户看不到失败原因，也分不清旧 IP 是否属于当前节点。

**代码比对找到的三个漏洞（为什么旧写法不行）**：

| 位置 | 旧写法 | 为什么不行 | 新写法 |
|---|---|---|---|
| `App.vue::loadIpInfo` 守卫 | `if (!manual && (ipLoading \|\| (ipInfo && lastIpQueriedNode === currentNode))) return` | 失败后 `ipInfo` 与 `lastIpQueriedNode` 都还在，自动重试即使被调用也直接 return，「15 秒后自动重试」成了空话 | 只在「同节点 + 有 IP + 无错误 + 未标旧」时跳过；失败/标旧后允许重试 |
| `App.vue::doRefresh` 重试条件 | `!ipInfo?.ip && coreRunning && …` | 有旧 IP 就永远不满足重试条件，失败一次后卡片永久停在旧值 | `(!ipInfo?.ip \|\| ipInfoStale) && …`，失败 15 秒后照常重查 |
| localStorage 缓存 | `{node, info}` 无时间戳；同节点恢复后不查询 | 跨启动恢复的是上次会话（甚至几小时前）的 IP，不标旧也不重查 | 存 `{node, info, ts}`；5 分钟内同节点才直接显示，旧缓存先标 `ipInfoStale=true` 再后台重查 |

**改动**：`App.vue` 新增 `ipInfoStale` / `ipInfoNode` / `IP_CACHE_FRESH_MS` / `ipErrText`；切到新节点而旧 IP 还挂着时先置旧并提示「节点已切换，正在确认新出口 IP…」，成功后清除；失败时保留旧 IP 但置 `ipInfoStale=true`，文案加「（上方为上次成功结果，可能已失效；15 秒后自动重试，也可点刷新）」；`HomePage.vue` 旧结果 IP 置灰 + 琥珀色「旧结果 / 重新查询中」徽标 + 「更新于 HH:MM:SS」；错误行改为 `v-if="ipError"` 与旧结果同屏；`app.css` 新增 `.p-exit-ip.stale` / `.ip-stale-tag` / `.p-ip-at`。

**真机验证（v1.0.3，01:23–01:27，桌面 App，订阅仍为 300G 用尽态）**：启动后旧缓存恢复的 `107.167.18.116` 置灰显示「旧结果」，下方红色「查询失败：HTTP 502（订阅流量可能已用尽或已到期：请到订阅站查看剩余流量/续费）（上方为上次成功结果，可能已失效；15 秒后自动重试，也可点刷新）」（截图核对）；`core.log` 01:23:30 失败后 01:23:51 再次出现「查代理IP失败」，证明确有旧 IP 时 15 秒自动重试恢复生效；期间无「已触发自动换节点」「节点超时且无可用节点」；SIGTERM 退出清理链完整（终端注入已清、内核 shutdown、三端口关闭、系统代理保持 0）。Dock 右键菜单截图确认含「选项 / 显示所有窗口 / 隐藏 / 退出」四项；实际点击受自动化权限限制（`osascript` -10004，视觉代理误点已停）未能单独触发——不过 Dock「退出」与 Cmd+Q 同为 NSApp `terminate:` → `RunEvent::Exit` → `cleanup`，该链路 v1.0.0/v1.0.2 已多轮日志验证，v1.0.3 未改退出代码。

**测试与发布**：Rust 75 passed / 0 failed / 1 ignored；Node 93 pass / 0 fail（proxy IP 契约补充 `ipInfoStale`/`ipInfoNode`/`IP_CACHE_FRESH_MS`/旧结果分支/「更新于」断言，版本断言 1.0.3）。DMG `ClashMimoV1_1.0.3_aarch64.dmg` SHA-256 `e677466c27594a2bdc124755a0ca95f178e99dbfa7f47cb651e9389d9ba12b42`；`ClashMimoV1.app.zip` SHA-256 `6da9895060a238b8b970db5184c5b2531c0ba5a5a904dff1ce7bcdbabdfdb8d2`；已发布 tag/Release `v1.0.3`。

**仍未覆盖**：充值/重置后的端到端真流量复核；24/48/72h 长测；订阅用量快照只在刷新成功时更新；占位名/到期识别依赖常见文案；Apple 签名+公证（用户决定暂不做）。
