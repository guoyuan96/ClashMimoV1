> 历史文档（原为符号链接，2026-12-27 实体化入仓防断链）：文中 V2 名称/端口/目录为当时记录，当前身份与端口以 README 顶部与 docs/engineering/00、02、03 为准。

# VueClashMimoV2 现状架构与职责边界

> 依据当前候选源码 `400ccc8` 反向整理。标记“现状”表示代码中已经存在；标记“待完善”表示不能据此推断实现已完整。

## 1. 当前技术栈

| 层 | 技术 | 当前职责 |
|---|---|---|
| UI | Vue 3 | 六个主页面、组件状态、交互、数据显示 |
| 桌面容器 | Tauri 2 / WKWebView | macOS 桌面窗口、前后端命令桥接 |
| 应用后端 | Rust | IPC 分发、配置、状态、进程、网络系统集成 |
| 代理内核 | mihomo v1.19.35（Go） | 代理协议、DNS、策略组、规则、连接和流量 |
| 特权执行 | macOS shell/helper v4 | 需要管理员权限的 TUN 内核/网络操作 |
| 本地存储 | JSON + 日志文件 | state、配置、core/error/traffic 日志 |

## 2. 现有模块与真实边界

| 模块/文件 | 现状职责 | 设计判断 |
|---|---|---|
| `src/App.vue` | 主状态、页面导航、业务调用、部分页面逻辑 | 仍较大；页面组件已拆分，但应用状态/编排仍集中 |
| `src/components/HomePage.vue` | 首页状态和代理控制 UI | UI 不应自行推断系统网络状态 |
| `src/components/NodesPage.vue` | 节点/策略组列表、筛选、选择、延迟展示 | 节点信息来自 Rust + mihomo `/proxies` |
| `src/components/SubscriptionsPage.vue` | 订阅管理、流量账本、订阅配置编辑 | 订阅凭据不应在普通状态响应中回传 |
| `src/components/RulesPage.vue` | 规则查看、增加、删除、恢复 | 规则变更必须校验并验证内核生效 |
| `src/components/SettingsPage.vue` | 端口、自启、DNS、IPv6、模式等设置 | 设置保存是跨持久化/系统/内核的事务 |
| `src/components/LogsPage.vue` | 日志筛选与展示 | 日志是诊断依据，不是运行状态的权威来源 |
| `src/main.js` | Tauri IPC 包装、错误上报、Vue 挂载自检 | 当前统一包装 `invoke('bridge')`；事件监听清理生命周期仍需核查 |
| `src-tauri/src/app.rs` + `src-tauri/src/app_parts/` | `app.rs` 仅留 import / `include!` 清单 / `#[cfg(test)]` 测试；业务按领域拆到 13 个片段（base、state_persist、traffic、log_and_threads、config_and_core、proxy_system、node_switch、core_tun、probe_network、ipc_dispatch、hot_update、bridge、lifecycle），`include!` 展开在同一模块 | 已物理拆文件（2026-12-27）；同一模块作用域、私有项未逐域 `pub(super)` 封装，后续需要再按域收窄可见性 |
| `ipc.rs` | IPC channel 名称、参数解析和错误码 | 仍使用通用 JSON Value；缺少编译期请求/响应类型 |
| `runstate.rs` | 运行状态机与代理状态枚举 | 应作为运行态唯一事实源，避免重复布尔状态 |
| `state_store.rs` | JSON 状态原子写入与备份 | 有基础原子写入；需要更充分故障注入测试 |
| `config_tx.rs` | 配置文件事务辅助 | 需与内核 reload 的实际副作用边界进一步统一 |
| `system_command.rs` | 系统命令执行和超时 | 需要验证异常子进程/管道持有等 macOS 行为 |

## 3. 进程与通信关系

```text
Vue UI (WKWebView)
  │ Tauri invoke: bridge(channel, arg: JSON)
  ▼
Rust bridge command
  │ spawn_blocking
  ▼
Rust dispatch + domain logic (app.rs)
  ├── mihomo HTTP controller: 127.0.0.1:19091 + Bearer secret
  ├── mihomo mixed proxy: 127.0.0.1:<user mixed port> (default 45617)
  ├── local DNS listener: 127.0.0.1:1054
  ├── macOS commands/APIs: networksetup, ifconfig, netstat, route, launchctl
  ├── privileged helper v4: privileged TUN start/stop/status operations
  └── Application Support: state/config/logs/kernel/Geo assets
```

通信原则：Vue 只发起产品命令并呈现后端确认的状态；Rust 负责业务编排和状态权威；mihomo 是代理数据平面；helper 只执行白名单内的高权限操作。控制器只绑定 loopback 并必须认证。系统代理和 TUN 不是同一个开关，也不能互相暗中覆盖。

## 4. 当前端口分配

| 端口 | 协议/用途 | 绑定/检查说明 |
|---|---|---|
| 45617 | mihomo mixed-port 默认值 | 用户可配置；启动前检查 TCP 占用 |
| 19091 | mihomo external-controller | loopback；Bearer secret；启动前检查 TCP 占用 |
| 1054 | mihomo DNS listen | loopback；启动前检查 UDP 占用 |
| 45618–45637 | 代理出口/IP 检查专用端口范围 | 保留，禁止设为 mixed-port |
| 46619 | 热更新静态服务器 | 只绑定 `127.0.0.1` |
| 46620 | 单实例锁/聚焦握手 | 只绑定 `127.0.0.1` |

当前内核启动主要检查 mixed/controller/DNS 三个端口。端口检查结果只证明本地监听资源是否冲突，不证明节点可用或互联网可达。必须继续做 controller health、代理 HTTPS 请求和出口 IP 检查。

## 5. 数据来源原则

- 配置意图：来自 `state.json` 和生成的 mihomo config。
- 内核运行状态：来自实际进程检查和 mihomo controller API。
- 系统代理状态：来自 macOS 当前主用网络服务的实际代理配置，并核对目标端口归属。
- TUN 状态：来自接口、IPv4/IPv6 路由、helper 状态和流量验证；不能只读配置布尔值。
- 节点状态：来自 mihomo `/proxies`、delay API 和实际连接测试。
- 网络质量：来自经指定代理路径的真实 HTTPS 吞吐测试；不能用节点 ping 单独替代。

## 6. 已知架构缺口

1. `app.rs` 仍承载大量业务域，改动影响面难以快速判断。
2. IPC 是 54 个字符串 channel + 通用 JSON Value，参数/响应结构未完全类型化，编译器不能检查 UI 与 Rust 的字段一致性。
3. `state` 响应合并了持久化状态和运行态字段；需要明确哪些字段是持久化、哪些是瞬时观测值。
4. IPC 命令失败后的状态快照恢复不能自动撤销所有外部副作用；系统代理、路由、进程、LaunchAgent 必须各自有补偿与验证。
5. 当前下载测速是多源 HTTP 下载估算，不等于 YouTube CDN/播放器 4K 实测。
6. `globalScript` 当前保存文本，但没有可验证的 mihomo 脚本执行语义；不应作为已生效功能宣传。
7. 资源下载校验、CI、签名、公证和发行安装流程尚未达到正式发行验收。

## 7. 渐进式架构修正原则

- 不推倒重写，不替换已稳定的 Tauri/Vue/Rust/mihomo 技术栈。
- 先为现有 IPC 和数据建立契约，再逐个抽离业务域。
- 新模块必须有明确所有权、输入输出、错误模型和测试；不能只按文件行数拆分。
- 先修 P0/P1 安全与网络正确性，再处理低风险美化和非核心功能。
- 保留现有回归测试；新测试不得通过删除旧断言或放宽条件来“通过”。
