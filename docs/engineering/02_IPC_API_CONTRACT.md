# IPC/API 契约（现状清单与目标规则）

> 当前 UI 与 Rust 通过一个 Tauri 命令 `bridge(channel, arg)` 通信。`arg` 和返回值均为 `serde_json::Value`，不是强类型 API。下表记录现有 channel；涉及动态结构的响应必须以对应实现为准，不能把示例字段误当成编译期保证。

## 1. 通用协议

- 传输：Vue `window.api.invoke(channel, arg)` → Tauri `bridge` → `spawn_blocking` → Rust `dispatch`。
- 参数：JSON Value；无参数时由前端传 `null`。
- 成功：返回该 channel 的 JSON Value。
- 失败：Tauri Promise reject，Rust 返回字符串错误；错误码目前通过错误文案分类（`ipc.rs::classify_error`），不是结构化错误对象。
- 日志：前端 bridge 失败和后端错误均写入 `error.log`；日志不能替代 UI 的即时错误状态。
- 并发：耗时系统/网络工作放在 blocking 线程；同一用户操作必须有互斥/代次/幂等保护。
- 安全：订阅 URL、节点凭据、控制器 secret 不得在无必要的 UI 状态或日志中暴露。

## 2. 现有 54 个 channel 清单

### 运行状态与连接

| Channel | 请求参数 | 当前返回/用途 |
|---|---|---|
| `state` | `null` | 状态对象：持久化设置、脱敏订阅、当前订阅、系统代理归属、内核运行态、RunState、流量快照、日志/配置路径等 |
| `version` | `null` | 内核运行时 `/version`；内核未运行时返回打包版本提示 |
| `toggle` | `boolean` 或 `{on:boolean}` | 开/关系统代理；返回操作结果字符串或错误 |
| `toggle-force` | `null` | 强制尝试接管系统代理；返回结果字符串或错误 |
| `settings` | 设置对象：`port`、`autostart`、`logLevel`、`allowLan`、`dnsOverride`、`ipv6` 等可选字段 | 保存设置、处理自启动和必要的内核重载；返回设置结果或错误 |
| `tun` | `boolean` 或 `{on:boolean}` | 开/关 TUN；返回结果字符串或错误 |
| `mode` | 模式字符串：`rule`、`global`、`direct` | 设置代理模式；返回中文结果字符串或错误 |
| `proxy-info` | `null` | 当前代理出口 IP/地区/ISP 等信息，内核不可用时返回错误 |
| `network-info` | `boolean`（是否强制刷新） | 网络接口、主用服务和相关网络诊断信息 |
| `wifi-info` | `boolean`（是否强制刷新） | 从 network-info 提取的 Wi-Fi 信息 |
| `proxy-leftovers` | `null` | 只读扫描旧版/残留代理配置 |
| `cleanup-proxy-leftovers` | 清理目标选择对象 | 清理明确选中的旧版残留，返回清理结果 |

### 订阅

| Channel | 请求参数 | 当前返回/用途 |
|---|---|---|
| `import-sub` | URL 字符串或 `{url,name?}` | `{count,msg}`；下载、解析并添加/更新订阅 |
| `switch-sub` | 订阅 ID 字符串 | `null`；切换当前订阅/策略组 |
| `refresh-sub` | 订阅 ID 字符串 | 结果字符串；刷新订阅并热重载 |
| `delete-sub` | 订阅 ID 字符串 | 结果字符串；删除订阅并重载 |
| `rename-sub` | `{id,name}` | `null`；重命名订阅并同步引用 |
| `reorder-subs` | 订阅 ID 数组 | `null`；保存订阅顺序 |
| `get-sub-url` | 订阅 ID | URL 字符串；仅编辑/复制 URL 时使用 |
| `get-sub-profile` | 订阅 ID | 原始订阅配置文本 |
| `save-sub-profile` | `{id,text}` | 结果字符串；校验并保存订阅配置、重载内核 |

### 节点与内核

| Channel | 请求参数 | 当前返回/用途 |
|---|---|---|
| `proxies` | `null` | mihomo `/proxies` 数据；节点、策略组及当前选择 |
| `select-proxy` | `{group,name}` | 切换指定策略组内当前节点；返回 `null` 或错误 |
| `select-node` | 节点名称字符串 | 切换当前节点；返回结果/错误 |
| `delay` | 策略组名称或 `全部` | 节点名到延迟结果的对象；基础设施错误与真实超时应区分 |
| `speedtest` | `null` | `{direct,proxy}`；两者各含 `ok/err/mbps/kbs/mbs/avgMbs/avgMbps` 等下载吞吐结果字段 |
| `node-detail` | 节点名称 | 节点协议/服务器/端口/TLS/UDP 等脱敏详情 |
| `get-kernel-config` | `null` | 生成后的内核基础设施 YAML 文本 |
| `save-kernel-config` | YAML 文本 | 校验并保存内核覆盖配置、重载 |
| `get-global-extend` | `merge` 或 `script` | 对应扩展配置文本 |
| `save-global-extend` | `{kind:'merge'|'script',text}` | 保存并尝试重载；`script` 当前执行语义未完成，不能宣称生效 |
| `geo-update` | `null` | 校验/恢复包内固定版本 Geo 资源（SHA-256 固定，不联网下载 latest）；内核在跑时热重载 |

### 规则、日志与文件

| Channel | 请求参数 | 当前返回/用途 |
|---|---|---|
| `rules-info` | `null` | 当前规则、分组和统计信息 |
| `add-rule` | 规则文本或对象 | 校验后添加规则并应用 |
| `delete-rule` | 规则标识/文本 | 删除规则并应用 |
| `restore-rules` | `null` | 恢复默认规则 |
| `logs` | `null` | 日志内容、分类计数、级别和 error.log 信息 |
| `clear-logs` | `null` | 清空内存日志/内核日志（按实现） |
| `save-traffic-log` | 日志文本 | 保存流量日志并返回大小等信息 |
| `read-traffic-log` | `null` | 读取流量日志文本 |
| `traffic-log-size` | `null` | 返回流量日志大小/更新时间等信息 |
| `open-log-dir` | `null` | 打开日志目录，返回执行结果 |
| `hide-window` | `null` | 隐藏窗口 |
| `copy-text` | 文本 | 写系统剪贴板 |
| `read-clipboard` | `null` | 读取系统剪贴板 |
| `client-error` | 文本或 `{message}` | `{ok,errorLog}`；接收前端错误日志 |

### 诊断与事务

| Channel | 请求参数 | 当前返回/用途 |
|---|---|---|
| `tx-status` | `null` | 只读事务状态：`{file,pendingCount,pending,recent}`；未完成事务（`in_progress/aborted/rollback_incomplete/recovery_failed`）需重点展示 |
| `tx-retry` | `null` | 写命令：对未完成事务执行核对性恢复（不重复原写操作），返回 `{recovered,failed,pending}` |
| `link-diag` | `null` | 只读代理链路诊断分层：本地端口 → 代理 HTTPS → 出口 IP → 节点延迟趋势 → 最近吞吐；不承诺第三方 CDN（如 YouTube 4K） |
| `node-health` | 节点名或 `{name}` | 只读节点健康分层：`configured/reachable/proxy_https/exit_ip/throughput`；非当前节点如实标 `unverified`，不切换节点 |
| `helper-integrity` | `null` | 只读 TUN 特权助手（当前 v5）/内核副本/sudoers 的属主、权限、版本、SHA-256 与最小权限规则报告；仅打包界面可调 |
| `global-script-status` | `null` | 只读能力声明：`{supported:false,applied:false,detail}`；当前 mihomo 不执行 `globalScript` |
| `diagnostics` | `null` | 只读脱敏诊断包对象（不含订阅 raw/URL、secret/token/password 值、邮箱与 URL 路径参数） |
| `export-diagnostics` | `null` | 写文件：在 `data_dir/diagnostics/` 导出 0600 脱敏诊断包，仅保留最近 10 份 |

## 3. 关键状态数据定义

### `state` 响应

`state` 当前不是纯持久化配置。它将 `state.json` 的配置字段与实时观测字段合并返回。实时字段至少包括：

- `subscriptions`、`subscription`：脱敏后的订阅，不包含原始 `raw` 和 URL。
- `running`、`systemProxyOn`：本应用是否实际接管系统代理。
- `systemProxyOwner`：`ours | off | other | unknown`。
- `systemProxyOther`、`activeServiceNow`：外部占用和当前主用服务信息。
- `coreRunning`、`runState`、`coreStartedAt`：内核运行观测。
- `speed`、`traffic`：速度和流量快照。
- `paths`：数据、状态、配置和日志路径。

必须注意：`tun` 是持久化/期望状态字段，不能单独代表真实 TUN 接口和路由已接管。真实 TUN 就绪必须结合接口、路由、helper 和数据面验证。

## 4. 目标 API 规则（后续渐进实施）

1. 新增接口优先使用具名请求/响应结构，不再扩散任意 JSON Value。
2. 每个接口定义：用途、输入字段、字段类型、必填/可选、返回字段、错误码、超时、幂等性、权限要求、数据来源。
3. 状态类响应区分 `desired`（配置意图）、`observed`（实际观测）、`health`（验证结论）和 `updatedAt`（观测时间）。
4. 错误返回结构化 `{code,message,retryable,details?}`；用户文案可本地化，程序判断不依赖错误字符串。
5. 对长任务使用明确的任务 ID/阶段事件，不能让 UI 仅凭请求 pending 推断后台状态。
6. IPC channel 名称、Vue 调用和 Rust handler 必须有自动一致性测试。
7. 状态刷新应提供数据新鲜度；超时/读取失败时返回 `unknown/stale`，不得伪造 `false` 或空字符串。

## 5. 契约变更流程

修改一个字段时，必须同步更新：调用页面/组件、Rust handler、数据来源、错误处理、文档、单元/集成测试。删除字段前必须全局搜索使用点。任何接口变更都要有向后兼容或迁移说明。

- `connections`：只读连接列表（脱敏字段）。
- `close-connection`：关闭指定连接。


## 热更新白名单（审计收窄，2026-12-27）

热更新/未知来源界面只许 8 个低敏通道：`client-error`、`global-script-status`、`hide-window`、`proxies`、`state`、`traffic-log-size`、`tx-status`、`version`。原始日志、诊断、连接、规则、出口 IP、本机网络等只许打包界面。`state` 响应不含订阅 raw/URL 与 `globalMerge`/`globalScript`/`kernelConfigOverride` 原文。
