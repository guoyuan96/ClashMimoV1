> 历史文档（原为符号链接，2026-12-27 实体化入仓防断链）：文中 V2 名称/端口/目录为当时记录，当前身份与端口以 README 顶部与 docs/engineering/00、02、03 为准。

# 需求—接口—测试追踪矩阵

> 以核心代理上网链路为主。测试编号是应建立的测试项；除非报告明确标记通过，否则不能认为已经通过。

| 需求 ID | 用户目标 | 当前接口/模块 | 关键数据来源 | 必须验证的测试 |
|---|---|---|---|---|
| REQ-APP-001 | 应用只运行一个实例 | 单实例监听器、`hide-window` | 46620 nonce 握手、窗口状态 | TEST-APP-001：双启动/端口被第三方占用 |
| REQ-CORE-001 | 内核正确启动并可控 | `state`、`version`、`start_core`、`stop_core` | 进程 PID/路径、controller API | TEST-CORE-001：启动、超时、崩溃、停止和端口释放 |
| REQ-CORE-002 | controller 安全可用 | `core_api`、`controller_secret` | 19091、Bearer secret、HTTP 状态码 | TEST-CORE-002：401/200、secret 损坏恢复、loopback 绑定 |
| REQ-SUB-001 | 导入并解析订阅 | `import-sub`、`refresh-sub` | HTTP 下载、YAML 解析、proxies 数量 | TEST-SUB-001：有效/无效/空节点/非 2xx/中断 |
| REQ-NODE-001 | 查看和切换真实节点 | `proxies`、`select-node`、`select-proxy` | mihomo `/proxies` | TEST-NODE-001：切换后读回实际节点，失败保持旧节点 |
| REQ-NODE-002 | 判断节点是否可用 | `delay`、`speedtest`、`proxy-info` | mihomo delay API、HTTPS 下载、出口 IP | TEST-NODE-002：连接失败分类、持续吞吐、出口正确 |
| REQ-PROXY-001 | 开启系统代理并真实上网 | `toggle`、`proxy-info`、`state` | macOS 主用服务、mixed-port、HTTPS 响应 | TEST-PROXY-001：实际配置/HTTPS/出口三重验证 |
| REQ-PROXY-002 | 关闭只撤销自己的代理 | `toggle(false)`、ProxyLease | 系统代理读回、租约记录 | TEST-PROXY-002：外部软件更改后关闭不覆盖外部值 |
| REQ-TUN-001 | TUN 接管流量 | `tun`、helper、配置重载 | helper status、utun、IPv4/IPv6 路由 | TEST-TUN-001：授权、接管、数据面、IPv4/IPv6 |
| REQ-TUN-002 | TUN 关闭并恢复 | `tun(false)`、补偿操作 | 路由/接口读回 | TEST-TUN-002：撤路由成功/失败/重试恢复 |
| REQ-PORT-001 | 端口冲突可识别 | `port_free`、`occupied_core_ports` | TCP/UDP bind/listener | TEST-PORT-001：45617/19091/1054 冲突与恢复 |
| REQ-STATE-001 | 设置与运行状态一致 | `settings`、`state_store`、`RunState` | state.json、macOS、mihomo | TEST-STATE-001：写盘失败/重载失败/LaunchAgent 回滚 |
| REQ-RECOVERY-001 | 失败/退出后可恢复 | cleanup、恢复记录、启动自检 | 进程、端口、代理、路由、state | TEST-RECOVERY-001：崩溃/强退/重启/恢复 |
| REQ-QUALITY-001 | 代理满足 4K 体验目标 | `speedtest`（现有估算）+ 待增强质量测试 | 代理路径 HTTPS 持续吞吐、真实 YouTube 播放 | TEST-QUALITY-001：60s × 3 轮 + 实际 4K 播放记录 |

## 完成判定

需求只有在以下信息全部存在时才算“工程完成”：

- 需求描述和验收条件明确；
- UI 操作和状态显示明确；
- IPC/API 请求与响应字段明确；
- 数据来源和权威状态明确；
- 正常、失败、取消、超时、并发和恢复流程明确；
- 对应自动化测试执行通过；
- 系统级场景有真实 macOS 证据或明确标记未验证。

| ID | 需求 | 实现位置 | 验证 | 当前状态 |
|---|---|---|---|---|
| ISO-005 | Vue/App 静态模块加载失败时保留非空基础窗口 | `index.html`, `src/main.js` | 动态导入启动路径检查；需补 WebView 故障注入 | 部分完成，WebView 未验证 |
| ISO-006 | state IPC 错误/超时/畸形数据不得伪装为关闭状态 | `src/state-contract.js`, `src/ipc-client.js`, `src/App.vue` | Node schema 与 timeout 测试 | 前端逻辑已覆盖；真实 IPC 故障注入未验证 |
| ISO-007 | 单个 IPC 调用超时不得阻断后续独立调用 | `src/ipc-client.js` | timeout/late rejection 单元测试 | Node 单元测试通过；Rust 后端取消未实现 |
| ISO-008 | 页面 render 故障不影响兄弟导航 | `PageErrorBoundary.vue`, `tests/fault-isolation.test.mjs` | Vue runtime renderer 注入测试 | 测试已编写；依赖缺失，本轮跳过 |
| ISO-009 | Rust 共享状态故障半径收敛 | `src-tauri/src/app.rs` | 锁/服务分域审计与行为测试 | 未关闭，P1 发布阻断 |
