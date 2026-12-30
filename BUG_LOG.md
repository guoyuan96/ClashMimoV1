## 2026-12-31 01:28 续修：查 IP 失败后旧 IP 冒充当次结果（标「旧结果」+ 恢复自动重试）；Dock 退出路径核对，v1.0.3

标签：#查IP #旧IP #旧结果 #自动重试 #ip缓存 #Dock退出 #v1.0.3

- 现场与根因（v1.0.2 未验项）：查 IP 失败后 `ipError` 有值，但首页模板 `v-if="!ipInfo?.ip && ipError"` 只在没有旧 IP 时显示错误，卡片仍把上次成功的 IP 当当前结果；且有三处让旧 IP 永远不刷新：① `loadIpInfo` 的守卫 `ipInfo.value && lastIpQueriedNode === currentNode` 在失败后仍成立，自动重试即使触发也直接 return；② `doRefresh` 的重试条件 `!ipInfo?.ip` 决定了有旧 IP 就永远不自动重试，失败文案却写着「15 秒后自动重试」；③ localStorage 缓存 `{node, info}` 无时间戳，跨启动恢复到同节点旧 IP 后既不重新查询也不标旧。
- 修复（`src/App.vue` / `src/components/HomePage.vue` / `src/styles/app.css`）：
  - 新增 `ipInfoStale`（是否旧结果）、`ipInfoNode`（当前显示的 IP 属于哪个节点）、`IP_CACHE_FRESH_MS=5 分钟`、`ipErrText`。
  - `loadIpInfo` 跳过条件改为「同节点 + 有 IP + 无错误 + 未标旧」才跳过；切到新节点而旧 IP 还挂着时先标旧并提示「节点已切换，正在确认新出口 IP…」，成功后再清；失败时有旧 IP 则保留并置 `ipInfoStale=true`，提示「查询失败：…（上方为上次成功结果，可能已失效；15 秒后自动重试，也可点刷新）」；内核未运行手动刷新也标旧；缓存写入改为 `{node, info, ts}`。
  - 缓存恢复：同节点且 `ts` 在 5 分钟内才直接显示不查（保留热更新重挂载不闪不重复查）；无 `ts` 或超过 5 分钟的先标「旧结果」再后台重查。
  - `doRefresh` 重试条件改为 `(!ipInfo?.ip || ipInfoStale)`，请求失败 15 秒后自动重试在「有旧 IP」时也生效。
  - 首页 IP 卡片：旧结果时 IP 置灰 + 琥珀色「旧结果 / 重新查询中」徽标，新增「更新于 HH:MM:SS」行；错误行不再只在无 IP 时显示（`v-if="ipError"`），有旧 IP 时错误与旧结果同屏可见。
- 真机验证（v1.0.3，01:23–01:27，桌面包 pid 90074/内核 90228，订阅仍为 300G 用尽态）：启动后旧缓存（无 ts）恢复出的 `107.167.18.116` 置灰并显示「旧结果」+ 红色「查询失败：HTTP 502（订阅流量可能已用尽或已到期：请到订阅站查看剩余流量/续费）（上方为上次成功结果，可能已失效；15 秒后自动重试，也可点刷新）」（截图核对）；`core.log` 01:23:30 失败后 01:23:51（约 15 秒后的刷新周期）再次「查代理IP失败」，证明有旧 IP 时 15 秒自动重试已恢复；全程无「已触发自动换节点」/「节点超时且无可用节点」；SIGTERM 退出清理链完整、三端口全关、系统代理保持 0。Dock 右键菜单经截图确认含「退出」（选项/显示所有窗口/隐藏/退出）；实际点击被自动化权限限制未单独触发（`osascript` -10004、视觉代理误点已停），该项与 Cmd+Q 同为 NSApp terminate → `RunEvent::Exit` → cleanup（v1.0.0/v1.0.2 已日志验证多轮），v1.0.3 未改退出代码。
- 单测：`tests/unit.test.mjs` proxy IP 契约新增 `ipInfoStale`/`ipInfoNode`/`IP_CACHE_FRESH_MS`/旧结果分支/「更新于」断言，版本断言 1.0.3；Rust 75 passed / 0 failed / 1 ignored；Node 93 pass / 0 fail。
- v1.0.3 打包发布：版本升 `1.0.3`；`tauri build --bundles app` 成功；桌面 `~/Desktop/ClashMimoV1.app` 替换为 1.0.3（ad-hoc 整包重签通过）；DMG `src-tauri/target/aarch64-apple-darwin/release/bundle/dmg/ClashMimoV1_1.0.3_aarch64.dmg`（SHA-256 `e677466c27594a2bdc124755a0ca95f178e99dbfa7f47cb651e9389d9ba12b42`，`hdiutil verify`、只读挂载 App 签名/版本 1.0.3 复核通过）；`ClashMimoV1.app.zip`（SHA-256 `6da9895060a238b8b970db5184c5b2531c0ba5a5a904dff1ce7bcdbabdfdb8d2`，解压后签名/版本复核通过）；tag/Release `v1.0.3`。
- 仍存：订阅用量快照只在刷新成功时更新；占位名/到期识别依赖常见文案（`used>=total` 不依赖）；订阅充值/重置前无法做端到端真流量复核；24/48/72h 长测未做；签名+公证按用户要求暂不做。

## 2026-12-30 21:15 真机二次复盘：v1.0.1 仍漏检配额用尽（真实信号是占位节点 + 用量头），v1.0.2 修复

标签：#配额耗尽 #占位节点 #流量已用完 #用量头 #真机实测 #v1.0.2 #自动换节点 #订阅刷新

- 现场（21:11 启动桌面 v1.0.1 后看到 20:48 的残留日志与订阅状态）：服务商在 20:48 推送的新订阅只剩 1 个节点 `[Ghepler] 流量已用完`（`server: 127.0.0.1`、`port: 1`），`state.json` 订阅 `remaining=0`、`used=322655564960 > total=322122547200`（300.50GB/300GB）。此时 mihomo 日志是 `dial PROXY ... 127.0.0.1:1 connect error: connection refused`，不再出现 `err code: 403`，所以 v1.0.1 的 403 文本识别没有命中：界面仍报「查代理IP失败：HTTP 502（已触发自动换节点，30 秒冷却）」「节点超时且无可用节点可切换」，续报日志「恢复节点选择：分组 Ghepler 里已没有节点 [Ghepler] 美国洛杉矶2」。启动日志误报已确认真实修复：21:11:34 只记「内核已由其他启动流程拉起，确认运行中」。
- 修复 13（按真实信号识别配额用尽）：`base.rs` 新增 `is_quota_placeholder_name`（流量已用完/用尽/用完/耗尽/不足、订阅/套餐/已到期/已过期/expired/流量耗尽等），`StatsDomain` 增加 `quota_exhausted`（域字段 10→11）；`probe_network.rs::download_sub` 新增纯函数 `quota_state_from_sub(proxies, usage, now)`，三种信号任一命中即 `quotaExhausted=true` 并写 `quotaNotice`：① 节点全为占位名；② `total>0 && used>=total`；③ `expireAt` 已过。结果随订阅对象落盘，充值后刷新自动变回 false。
- 联动：`node_switch.rs::pick_fastest_alive_excluding` 排除占位名候选；`quota_blocked_recent` 在 `quota_exhausted` 为真时持续返回 true（不再只靠 10 分钟 403 节流），`trigger_node_switch`/查 IP/接管验证全程暂停自动换节点；新增 `recompute_quota_state_from_state` 并在 setup、seed 下载、import-sub、refresh-sub、switch-sub、delete-sub 后调用，首次进入用尽态写一条「level=warning 订阅流量已用尽或已到期：已用 … / 总量 …；已暂停自动换节点，请到订阅站续费/重置流量」；`verify_current_node_or_switch`/`proxy_info` 文案统一为「订阅流量可能已用尽或已到期…」，不再写死「节点返回 403」；refresh-sub 返回消息带配额提示。UI `SubscriptionsPage.vue`：剩余为 0 或 quotaExhausted 显示「流量已用尽」，用尽时显示红色状态行。
- 真机验证（v1.0.2，21:11–21:12）：启动 pid 57641/内核 57793，启动日志无「内核已自动重启」；点订阅页刷新 → `state.json` 写入 `quotaExhausted=true`、`quotaNotice`，core.log 出现对应 warning，界面显示红色状态行「已用 300.50 GB / 总量 300.00 GB；已暂停自动换节点，请到订阅站续费/重置流量」；点首页代理 IP 刷新 → 日志「查代理IP失败：HTTP 502（订阅流量可能已用尽或已到期：请到订阅站查看剩余流量/续费）（已暂停自动换节点）」，不再出现「已触发自动换节点」「节点超时且无可用节点可切换」，无自动切换线程。Cmd+Q 退出清理链完整、三端口全关、系统代理保持 0；`transactions.json` 40 条全 committed。
- 单测：`app.rs` 新增 `quota_exhausted_detected_from_real_provider_signals`（占位名/用量头/到期/正常四类）；Node 域字段计数 10→11、版本断言 1.0.2。结果 Rust `75 passed / 0 failed / 1 ignored`；Node `93 pass / 0 fail / 0 skip`。
- v1.0.2 打包发布：版本升 `1.0.2`；`tauri build --bundles app` 成功；桌面 App 替换为 1.0.2（签名通过）；DMG `src-tauri/target/aarch64-apple-darwin/release/bundle/dmg/ClashMimoV1_1.0.2_aarch64.dmg`（SHA-256 `8ec7f65a104fb35082243f83c50254a9da9542c2998de7d0193b89b0de0939eb`，`hdiutil verify` 通过、只读挂载 App 签名通过、版本 1.0.2）；`ClashMimoV1.app.zip`（SHA-256 `6350a870c87b2642773fabed500809cbcefa3ed01a1f1be13575d1ed412db046`）；tag/Release `v1.0.2`。临时截图与旧版备份已清理。
- 仍存/未验：① 配额充值/重置前无法做 V1 真流量端到端复核；② 占位名/到期识别依赖常见中英文文案，服务商换新文案需同步扩展（用量头 `used>=total` 这条不依赖文案）；③ 仍未做 Dock 右键退出单点、24/48/72h 长测、Apple 开发者签名+公证。

## 2026-12-30 300G 流量用尽复盘：配额耗尽识别 + 启动误报修复 + v1.0.1 重打包

标签：#流量用尽 #300G #403 #配额耗尽 #自动切换 #启动日志误报 #v1.0.1 #重打包 #复盘

- 事实核对（为什么节点全挂）：`state.json` 订阅 `Ghepler` 的 `subscription-userinfo` 快照（更新时间 2026/12/29 20:23:30）为 `total=322122547200`（300 GiB）、`downloadBytes/used=314056580056`（292.5 GiB，97.5%）、`remaining=8065967144`（7.51 GiB）、到期 2027/06/22。之后 V1 `traffic.log` 记录：12-29 21:00 时段 1.56 GB、22:00 1.81 MB、23:00 2.96 MB、12-30 00:00 2.97 MB、01:00 1.44 MB、02:00 1.99 MB、03:00 63.72 MB、20:16–20:19 约 22 KB（合计约 1.63 GiB；21:00 那 1.56 GB 发生时 V1 系统代理在线，为真实过代理流量，日志无 `speedtest` 调用记录，自动验证只查 3 个 IP 站点）。V1 全量账本（`traffic-stats.json`：12-27 39.00 MB + 12-29 1.83 GB + 12-30 70.14 MB）≈ 1.94 GiB。结论：300G 在 12-29 20:23 前已被用掉 97.5%，V1 自身自动行为没有 300G 级流量（`speedtest` 无 UI 入口、自动验证为几 KB 级 IP 查询、内核健康检查 gstatic/300s）；余额最后 5–7 GiB 由 V1 之后约 1.7 GiB + 其他代理/设备消耗（V1 账本不含 V1 未运行时的 Clash Verge 流量，无法还原全部去向）。
- 今天 12-30 20:16–20:19 桌面 v1.0.0 复现：全部节点返回 `can not connect remote err code: 403`（mihomo 日志），查 IP HTTP 502，20:17:06「接管前验证：当前节点 [Ghepler] 美国洛杉矶2 真流量不通（HTTP 502）」→ 20:17:09「自动切换失败：在 /proxies 里找不到包含候选节点的订阅分组」（桌面 v1.0.0 仍是旧候选过滤）→「系统代理已开启但真流量验证失败：当前节点真流量不通且无可用节点可切换」——403 被误报成普通超时/无可用节点。
- 新修 11（配额耗尽 403 识别与降噪）：`base.rs::StatsDomain` 新增 `quota_403_at`；`node_switch.rs` 新增 `is_quota_exhausted_line`（匹配 `dial PROXY/GLOBAL` 且 `err code: 403`/中文流量用尽或到期字样）、`note_quota_exhausted`（10 分钟节流提示「节点返回 403：订阅流量可能已用尽或已到期，请到订阅站查看剩余流量/续费（已暂停自动换节点…）」）、`quota_blocked_recent`；`maybe_switch_on_timeout` 先识别 403 并记录，`trigger_node_switch` 在 10 分钟内直接跳过（不再每 30 秒全量测速 39 节点/刷误导日志）；`verify_current_node_or_switch` 遇 403 停止换节点并返回「订阅流量可能已用尽或已到期（节点返回 403），请到订阅站查看剩余流量/续费」；`probe_network.rs::proxy_info` 失败时若 403 标志有效在错误和日志追加同义提示（不再报「已触发自动换节点」）。
- 新修 12（启动日志误报「内核已自动重启」）：`core_tun.rs::polling_loop` 在 `ensure_core` 前后记录 `core_pid`，新增 `same_core_pid_after_ensure`；pid 非 0 且未变时记「内核已由其他启动流程拉起，确认运行中」，不再因 `Ok("内核已启动")` 不等于 `Ok("内核已在运行")` 而误报「内核不在（常驻模式），自动拉起内核 / 内核已自动重启」（今天 20:16:42.332 pid=37135 后 0.14s 误报实证）。
- 单测：`app.rs` 新增 `quota_403_line_detection_and_pid_restart_classification`；`tests/unit.test.mjs` 领域字段计数 9→10、版本断言 1.0.1。结果 Rust `74 passed / 0 failed / 1 ignored`；Node `93 pass / 0 fail / 0 skip`。
- v1.0.1 重打包与发布：版本 `package.json`/`tauri.conf.json`/`Cargo.toml` 升 `1.0.1`；`CARGO_NET_OFFLINE=true npm run tauri -- build --target aarch64-apple-darwin --bundles app` 成功（vite 构建并重签 `renderer-dist` 9 文件、release 编译 1m）；二进制核对含新 403 提示与 pid 判定字符串；桌面 `~/Desktop/ClashMimoV1.app` 已替换为 1.0.1 且签名验证通过（旧 v1.0.0 备份已清理）；`hdiutil create` 手工生成 DMG（`hdiutil verify` 通过、只读挂载复核 App 签名通过）；仓库根 `ClashMimoV1.app.zip` 重打；SHA-256：DMG `65ab5a2d7988fd4cc2726d8c0141bb826d8a36185787eeedc1a8ebb3c7bee359`、zip `57aa58783ccba6651a986eb09397da1a8e6c2452bbb175b29e476ef21be955f5`；提交推送、tag 与 GitHub Release `v1.0.1`。
- 仍存/未验（如实）：① 订阅用量只在刷新订阅成功时更新，用尽后刷新被服务商拒绝则页面仍显示 12-29 快照「剩余 7.5 GiB」，不会自动变「已用尽」；② 403 识别基于当前 mihomo 日志文本（provider 若改错误码/文案需同步）；③ 配额充值/重置前无法做 V1 真流量端到端复核；④ 仍无 24/48/72h 长测、无 Apple 公证。12-30 上一段「12-30 的候选过滤修复尚未重新打包」由 v1.0.1 重打包解决（见上）。

## 2026-12-30 关闭 Clash Verge 后接管测试 + 审计排查报告 + 自动切节点候选过滤 bug

标签：#真机验收 #关闭ClashVerge #系统代理接管 #自动切换 #内置伪节点 #COMPATIBLE #审计方法 #报告 #节点全挂

- 接管测试前置：Clash Verge 主进程（19821）用 `SIGTERM` 退出（`osascript quit` 被 macOS 拒 `-10004`），其 `verge-mihomo`（19852）随后退出；root 常驻服务 `clash-verge-service`（634）仍在但空闲。核验 `nc 127.0.0.1 7897` closed、系统代理三协议 Enable=0、V1 端口与 47617 全 closed、`error.log` 基线 10273 字节（SHA-256 `a966dbdf…f5493`）、`transactions.json` 40 条全 committed。
- 启动 V1（桌面 v1.0.0 `.app`）：App pid 36982，root 内核 pid 37135（v5 助手拉起）；47617/19092/47639 监听。
- 接管动作：点首页「系统代理」开关后 `scutil --proxy` 三协议 Enable=1 → 127.0.0.1:47617；`tx-1798633019987-1 open-proxy` 4 步全 ok 并 committed；点关后 Enable=0、`networksetup -getwebproxy Wi-Fi` → `Enabled: No`、`close-proxy committed`；Cmd+Q 退出清理日志链完整（RunEvent::Exit→入口→开始→终端注入清除→结束），V1 App/root 内核退出、三端口全关、系统代理保持 0。**OS 层接管链路通过**。
- 端到端真流量**未通过（环境原因）**：当前节点 `[Ghepler] 美国洛杉矶2` 查 IP HTTP 502；对 39 个订阅节点用 controller `/proxies/<name>/delay` 8 秒超时、两个 URL 复核全部 503/504（0 存活）；直连与规则直连 baidu 200。`error.log` 新增 2 行（10273→10646）：`自动切换失败：在 /proxies 里找不到包含候选节点的订阅分组…` 与 `系统代理已开启但真流量验证失败：当前节点真流量不通且无可用节点可切换…`。`transactions.json` 最终 40 条全 committed、0 pending。
- 修复 10（候选过滤漏内置伪节点）：`node_switch.rs::pick_fastest_alive_excluding` 旧过滤只排 `DIRECT/REJECT/GLOBAL/PROXY`；`/proxies` 里无 `all` 字段的内置项还有 `COMPATIBLE/PASS/PASS-RULE/REJECT-DROP`，真实节点全挂时 `COMPATIBLE` 延迟测试 78ms 被当唯一存活候选，后续必然找不到包含它的订阅分组并输出误导日志。修复：`base.rs` 新增 `is_builtin_proxy_name` 统一排除 8 个内置/别名，`pick_fastest_alive_excluding` 改用它；`app.rs` 新增单测 `builtin_proxy_names_excluded_from_switch_candidates`。
- 报告：新增 `docs/engineering/10_AUDIT_METHOD_AND_CASES.md`（审计逻辑、七类交叉比对、10 个问题"为什么不行"、3 个完整排查示例、接管测试记录与边界）。README 顶部当前状态同步。
- 验证：Rust `cargo test --lib` 73 passed / 0 failed / 1 ignored；Node `node --test tests/*.test.mjs` 93 pass / 0 fail / 0 skip。临时截图 `/tmp/v1-home.png` 已删。未重新打包，桌面 v1.0.0 二进制仍是旧候选过滤。
- 附带观察（未改代码）：启动日志 42.332「内核已以管理员权限常驻启动 pid=37135」后 0.14s 出现「内核不在（常驻模式），自动拉起内核 / 内核已自动重启」，实际 pid 未变，日志口径仍可能误报，留待后续按 pid 前后是否变化判定。

## 2026-12-30 v1.0.0 真机验收：系统代理 / TUN / 点 X 隐藏 / Cmd+Q 退出清理

标签：#真机验收 #系统代理 #TUN #退出清理 #点X隐藏 #日志 #v1.0.0

- 环境：桌面 `~/Desktop/ClashMimoV1.app` v1.0.0（arm64、ad-hoc 签名），v5 特权助手拉起 root 内核；启动日志「内核已由其他启动流程拉起，确认运行中」（不再误报「内核已自动重启」），47617/19092/47639 正常监听。
- 点 X 隐藏（2026-12-29 21:40 日志已验）：窗口隐藏、App 与 root 内核保留、端口继续监听。
- 系统代理开启：点击首页开关后 `scutil --proxy` 三协议 Enable=1 指向 127.0.0.1:47617；走 47617 访问 `http://www.baidu.com` 200（0.08s）；日志「接管前验证：当前节点 [Ghepler] 美国洛杉矶2 真流量查到出口 IP 107.167.18.116，真通」；`transactions.json` `open-proxy committed`。
- 系统代理关闭：点击开关后 `scutil --proxy` 三协议 Enable=0；`networksetup -getwebproxy Wi-Fi` 为 `Enabled: No`；`close-proxy committed`；内核仍常驻运行。
- TUN 开启（系统代理已关）：日志「TUN 已接管数据包：虚拟网卡 utun7 已创建，分流路由走 utun7（热重载，内核未重启）」；`state.tun=true`；`utun7 inet 198.20.0.1`；`netstat -rn` 出现 `1/2/4/8/16/32/64/96… → utun7` 分流路由；不带任何代理环境变量 `curl https://api.ipify.org` 返回 `107.167.18.116`（与节点出口一致，实证流量确实走 TUN）；系统代理保持 0。
- TUN 关闭：日志「TUN 已关闭（热重载，内核常驻未杀…）」「关 TUN 清理终端注入：终端环境变量已清除」；`state.tun=false`；utun7 接口与 utun7 路由均清零；默认路由回 en1；直连与 47617 代理访问均 200。
- Cmd+Q 完全退出（系统代理处于开启时）：日志链「收到 RunEvent::Exit（Dock 退出/Cmd+Q），退出清理」→「退出清理入口」→「退出清理开始：还原网络、清终端注入、停内核」→「退出还原终端注入：终端环境变量已清除」→「退出清理结束」；App（38750）与 root 内核（38899）退出；47617/19092/47639 全关；`scutil --proxy` 三协议 Enable=0、Wi-Fi proxy `Enabled: No`；`transactions.json` 最新 `tun-toggle/open-proxy/close-proxy` 均 committed；`~/.zshrc` 等无 47617 残留；`~/proxy` 守卫按端口监听导出（Clash Verge 7897 在监听导出 7897；47617 已关不导出）。
- 日志/错误：整个测试期间 `error.log` 无新增（仍为 2026-12-27 12:41、10273 字节）；`transactions.json` 40 条全部 committed、0 pending。
- 方法/清理备注：WebView AX 仅骨架，使用窗口截图坐标点击（computer-use）；期间系统「绕过无预览窗口选择器」授权框已点「允许」；测试截图/临时 Swift 工具全在 `/tmp`，测试完已删除（`/tmp` 本次临时文件 0 残留）。
- 仍未做/未验：关闭 Clash Verge 后从系统代理切到本软件接管（当前 Clash Verge 进程在运行）；Dock 右键退出菜单（与 Cmd+Q 同走 RunEvent::Exit，未单独点）；24/48/72h 长测；Apple 开发者签名与公证。

## 2026-12-29 v1.0.0 最终全量检查 + 打包发布

标签：#发布 #v1.0.0 #打包 #DMG #全量检查 #未签名

- 最终全量检查：Node `node --test tests/*.test.mjs` 93 pass / 0 fail / 0 skip；Rust `cargo test --offline` 72 passed / 0 failed / 1 ignored；工作区修改前干净（HEAD `2fc9c29`）；桌面无残留 `ClashMimoV1`/内核进程（仅 Clash Verge 的 `verge-mihomo` 运行），不会与构建冲突。
- 构建：`CARGO_NET_OFFLINE=true npm run tauri -- build --target aarch64-apple-darwin --bundles app dmg` 编译 release 成功（beforeBuildCommand 先 `vite build` 并重新签名 `renderer-dist` 9 文件），`.app` 产物 `src-tauri/target/aarch64-apple-darwin/release/bundle/macos/ClashMimoV1.app`。校验：`file`/`lipo` 为 arm64，`Info.plist` identifier `com.guoyuan.vueclashmimo.gptv1`、版本 `1.0.0`、最低 macOS 11.0，Resources 含 core（`mihomo-darwin-arm64` + geo）、`LICENSE`、`licenses/`、`RELEASE_NOTES.md`。
- DMG 失败与处理：Tauri 自带 `bundle_dmg.sh` 在本机新版 macOS 上因 `hdiutil attach` 输出里的 `/dev/disk4s1` 被脚本当正则传给 grep，报 `grep: bad regex '/dev/disk4s': brackets ([ ]) not balanced` 并留下挂载的 `rw.18601.*.dmg`；已 `hdiutil detach /dev/disk4` 并清理临时 rw dmg，改用 `hdiutil create -volname ClashMimoV1 -srcfolder <stage> -ov -format UDZO` 手工生成 DMG（staging 内 `.app` + `Applications -> /Applications` 软链），`hdiutil verify` 通过，`hdiutil attach -readonly` 复核内容与签名后卸载。
- 签名：对 `.app` 执行 `codesign --force --deep --sign -` 整包 ad-hoc 签名，`codesign --verify --deep --strict` 通过（非 Apple 开发者签名、未公证；首次打开按 `RELEASE_NOTES.md` 右键「打开」/ 去隔离）。
- 产物与 SHA-256：桌面 `~/Desktop/ClashMimoV1.app`；DMG `ClashMimoV1_1.0.0_aarch64.dmg`（34M）`e875200c00c8c12f7ed60ff2f83791bba801d6c46f60f79ccca77f82fb8a412a`；仓库根更新 `ClashMimoV1.app.zip`（29M）`8b5fedc86a58d339dac17de7362220eb704dfb9f8c2c9a4e78939a84d9d06d7e`。
- 发布：更新 README 顶部「当前状态」与 BUG_LOG，提交并推送 `main`，打 annotated tag `v1.0.0`，`gh release create v1.0.0` 附 DMG + `.app.zip`（Release 说明附 SHA-256）。
- 未做：真机 GUI 点击（点 X 隐藏 / Dock 退出 / TUN 开关 / 系统代理开关）、关闭 Clash Verge 后接管、TUN 实际接管、24/48/72h 长测、Apple 开发者签名与公证。

## 2026-12-29 桌面 ClashMimoV1 工程审计 + 日志/文档/debug 核对 + bug 修复

标签：#日志并发 #sudoers校验 #state迁移 #事务 #TUN #内核重启日志 #流量账本 #只读审计 #debug

- 审计范围：`src-tauri/src/app_parts/*`（15 片段）、`src-tauri/src/*.rs`、`tests/*.test.mjs`、当前运行日志 `logs/core.log`、`logs/error.log`、`state.json`、`transactions.json`、`README.md`、`docs/engineering/08/09`、`src-tauri/target/debug` 与 `debug_assertions` 分支；运行态只读核对（未点开关、未改系统代理/TUN）。
- 修复 1（日志并发写交错）：`error.log` 出现 `ts+00:00ts+00:00 [error] [error] level=...` 两条日志拼成一行的乱码（2026-12-27 02:42 实证）。根因：`writeln!(fh, "{} [error] {}", ts, line)` 被拆成多次 write，多线程并发（bridge FORBIDDEN、client-error 界面错误、panic 钩子、状态锁中毒）交错写入。修复：`log_and_threads.rs` 新增 `LOG_WRITE_LOCK` + `append_log_line_raw`（整行拼好后单次 `write_all`）+ `append_log_line`（锁内轮转 5MB + 整行写）+ `rotate_log_safe`；`append_error_log`、`push_log`（core.log，移除 Shared 锁内每 500 行轮转）、`write_panic_diagnostics`（不取锁防 panic 持锁死锁，仍单次 write）、`bridge.rs::append_error_log_direct`、`state_persist.rs::log_state_persist_error`、`config_and_core.rs` controller secret 告警全部收口；`polling_loop` 轮转改 `rotate_log_safe`。锁序只允许先放 Shared 再取 LOG_WRITE_LOCK。
- 修复 2（v5 sudoers 被误判最小权限不通过）：`diagnostics.rs::sudoers_rule_ok` 逐行要求含 `NOPASSWD:`，遇到 v5 安装脚本写入的 `Defaults!<helper> env_reset, !setenv, secure_path=...` 行直接 return false。修复：接受并严格校验仅绑定本助手的 Defaults 行（只允许 env_reset/!setenv/secure_path=固定 secure 路径，拒绝 Defaults!ALL 与其他选项），其余行仍要求恰好 start/stop/status 三条精确命令。
- 修复 3（真机 helper-integrity 恒报 upgradeRequired）：`/etc/sudoers.d/vueclashmimo-gptv1` 为 `0440 root:wheel`，当前管理员不在 wheel 组（`id -Gn` 无 wheel，`cat` 报 Permission denied），旧写法 `read_to_string(...).unwrap_or_default()` 把空串判成规则非法。修复：读得到按内容严格校验；读不到则以 v5 助手 `sudo -n helper status` 成功为可用性依据，不再误报，报告新增 `sudoersFileReadable` 并在 summary 写明未直读校验。
- 修复 4（state 迁移覆盖用户模式）：`state_persist.rs::migrate_state` 在 `ruleDefaultApplied != Some(true)` 时无条件插 `mode="rule"`，会把旧状态里用户明确选择的 `global`/`direct` 在升级首启重置为 `rule`。修复：仅 mode 缺失/非法才回落 `rule`，保留合法用户选择，仍补 `ruleDefaultApplied=true`。
- 修复 5（系统代理异步验证失败文案自相矛盾 + 手动选节点被覆盖）：`core_tun.rs::verify_current_node_or_switch` 失败返回「…未接管系统代理，原代理设置保留」，而 `start_all` 现在先写系统代理并回读成功、再异步验证，日志出现「系统代理已开启但真流量验证失败：…未接管系统代理…」。修复：错误改为「当前节点真流量不通且无可用节点可切换」；并在自动换节点前检查 `selectionSource == "manual"`，手动节点不被自动切换静默覆盖（与 P1-004 一致）。
- 修复 6（轮询误报「内核已自动重启」）：`logs/core.log` 2026-12-29 00:26:25.789 `内核已以管理员权限常驻启动 pid=1343` 后 0.2s 出现 `内核已自动重启`。根因：启动线程持有 `claim_start` 拉起内核时，`polling_loop` 的 `ensure_core→start_core` 等锁后看到 `core_running` 直接返回 `Ok("内核已在运行")`，轮询无条件打印「已自动重启」。修复：`polling_loop` 区分 `Ok("内核已在运行")`（记「内核已由其他启动流程拉起，确认运行中」，不谎报重启）与真实重启（先记「自动拉起内核」再记「已自动重启」）。
- 修复 7（TUN 授权取消残留 aborted 事务）：`ipc_dispatch.rs` 的 `tun` 分支原先先 `tx_begin("tun-toggle")` 再 `ensure_tun_helper`，用户点取消/失败 `?` 提前返回，`TxRun::Drop` 留下 `aborted` 记录（下次启动被当未完成事务恢复）。修复：`tx_begin` 移到助手确认之后；`monitor_tun_learn` 只读保持在前。
- 修复 8（写命令静默忽略内核 API 失败）：`mode` 分支 `if mode=="global" { let _ = PUT /proxies/GLOBAL }`、`select-proxy` 分支 `let _ = PUT /proxies/PROXY` 忽略结果，可能「模式/分组改了但流量仍走旧链路」假成功。修复：失败记 `tx.step(false)` 并 `tx_fail_and_rollback(..., runtime_reload=true)`，成功记 step。
- 修复 9（`traffic.rs` 无保护 `unwrap()`）：`record_traffic_sample`（2 处）/`traffic_snapshot`（1 处）改 `match`/`let-else`，`traffic` 缺失时安全返回默认快照，不 panic。
- 测试：`src-tauri/src/app.rs` 新增 3 个用例（`migrate_state_keeps_explicit_mode_and_sets_rule_default_flag`、`append_log_line_writes_whole_lines_under_concurrency`、diagnostics 用例补 v5 Defaults 合法/Defaults!ALL 拒绝/未白名单选项拒绝/空内容拒绝）；`tests/unit.test.mjs` 同步系统代理异步验证文案断言并断言旧文案不存在。结果：Rust `cargo test --offline` **72 passed / 0 failed / 1 ignored**；Node `node --test tests/*.test.mjs` **93 pass / 0 fail / 0 skip**。
- 日志/运行态核对结论（只读）：① `logs/error.log` 最后一条为 2026-12-27 12:41，之后无新错误；其中 FORBIDDEN 为旧未签名热更新界面（数据目录 `renderer-dist` 已不存在，现用包内界面）遗留、`TUN 特权助手安装/升级失败：` 空原因为旧版只取 stdout 的遗留（现 `run_cmd_interactive` 已收退出码+stderr 并区分取消），均非现行 bug；② `logs/core.log` 2026-12-29 00:26:25–00:26:40 mihomo `dns resolve failed ... dial tcp 223.5.5.5:443 / 120.53.53.53:443 connect: network is unreachable` 同时段外网不可达（00:33 `curl http://www.baidu.com` 200、默认路由 en1→192.168.5.1 正常），属当时 Wi-Fi 短暂断网而非 DNS 配置错误；内核 pid 1343 常驻、`127.0.0.1:19092/version` 200；`state.json` 当前 `mode=rule, tun=false, stateRevision=52, selectionSource=auto`，`transactions.json` 40 条且 0 pending；③ `src-tauri/target/debug` 仅 cargo 缓存/无 debug 可执行残留，`dev_core_dir()` 的桌面路径探测仅在 `debug_assertions` 下生效，release 恒 None；代码中无 `console.log`/`TODO`/`FIXME`/`todo!()` 残留（仅单测字样）；`App.vue` 有 2 处 `v-if="false"` 死代码（已记录，未删避免行为变化）。
- 文档：README 顶部新增「当前状态（2026-12-29 审计修复后，以此为准）」，修正点 X / Dock 退出口径矛盾（旧 Dock 条目注明已回退）、“未完成”清单、TUN 助手安装与 renderer-dist 过时说明；`docs/engineering/09` 顶部补 2026-12-29 审计口径（Shared 四锁、15 片段、助手 v5 已装、剩余项）。
- 未做：重新打包 `.app`（需先退出正在运行的 App）、真机 GUI 点击、TUN 实际接管验收、关闭 Clash Verge 后接管、24/48/72h 长测。

## 2026-12-27 点 X 与退出区分修复
- 现象：点 X 也完全退出，与 Dock「退出」无区别，用户指出 X 关闭和退出不同。
- 根源：上一版把 CloseRequested 与退出合并（关窗即 cleanup+exit），定位错误。点 X=CloseRequested；Dock 退出/Cmd+Q=NSApp terminate，tao 未实现 applicationShouldTerminate，终止直达 WillTerminate，Tauri 以 RunEvent::Exit/ExitRequested 送达，prevent_close 只拦单次关窗、拦不住终止。
- 修复（学 Clash Verge）：CloseRequested 未退出中→prevent_close+hide 隐藏后台、内核常驻、Dock 点击 Reopen 恢复，quitting 中放行；ExitRequested/RunEvent::Exit→cleanup 还原网络停内核后 exit(0) 一次完全退出。备份 *.bak-20261227-xhide。
- 验证：VM Node 全量 93 项 92 过 1 跳过 0 失败，已同步 Mac；Rust 编译/打包/真机未验。打包后验点 X 后台仍在、Dock 恢复、Dock 退出一次全消失且 core.log 有退出清理开始/结束。

## 2026-12-27 security 篡改密文测试偶发失败

- 现象：`sub_url_wrong_or_missing_key_keeps_ciphertext` 断言 errs.len() left 0 right 1（security.rs:471）。
- 根源：测试改 Base64 倒数第二字符模拟篡改，密文长度使该字符只含填充位时，A↔B 解码后字节不变，解密成功不报错——断言写法问题，非加密代码问题。
- 修复：解码后翻转中间密文字节再编码，篡改必然生效。备份 security.rs.bak-20261227-tamperfix。
- 验证：VM Node 93 项 92 过 1 跳过；Rust 真机 cargo test 待重跑打包确认。

## 2026-12-27 Dock 图标退出不触发 cleanup
- 现象：Dock 图标右键「退出」（非点 X）后仍后台运行、要点第二次，core.log 无退出清理记录。
- 根源：Dock 退出先关窗，旧 CloseRequested prevent_close+hide 取消终止，ExitRequested 未触发，cleanup 不跑、内核残留。
- 修复：CloseRequested 不再拦截，直写日志→cleanup→exit(0)；ExitRequested 同路；Exit 兜底；cleanup 入口先直写日志再取锁。备份 *.bak-20261227-dockquit。
- 验证：Node 全量 91 项 90 过 1 跳过 0 失败，已同步 Mac；打包与 Dock 真机退出未验。

## 2026-12-27 退出进程未结束定位修复
- 证据：18:37 新包启动内核常驻，core.log 无退出清理记录，运行应用列表无界面进程。点 X 按设计隐藏后台+内核常驻；Cmd+Q 才完全退出。
- 根源三处：CloseRequested 用 &guard.quitting 持 runtime 锁进 cleanup 可同线程死锁；stop_core 子进程句柄为空直接返回不杀内核（认领/root 标记丢失时残留）；cleanup 无入口日志无法定位。
- 修复：quitting 复制 bool；stop_core 句柄为空先助手 stop 再按 pid 核对命令行 kill 并等端口释放；cleanup 入口/结束直写 core.log 不取锁。备份 *.bak-20261227-exitfix。
- 验证：回归断言已加；打包真机 Cmd+Q 后查活动监视器无 clash-mimo-v1/mihomo、core.log 有退出清理开始/结束。

## 2026-12-27 退出要点两次、后台残留
- 现象：ClashMimoV1 已退出仍在后台运行，要点第二次。根源：Cmd+Q/Dock 退出时窗口 CloseRequested 的 prevent_close（点 X 隐藏到后台）取消了终止，ExitRequested 只 cleanup 不结束进程。
- 修复：lifecycle.rs ExitRequested 中 cleanup 后 std::process::exit(0) 一次完全退出；点 X 隐藏不变；无托盘。备份 lifecycle.rs/tests/unit.test.mjs/README.md/BUG_LOG.md 各 .bak-20261227-quitonce。
- 验证：VM Node 全量 91 项 90 过 1 跳过 0 失败（新增回归断言）；Rust 编译/打包/真机 Cmd+Q 未验，需 Mac 打包后验。

## 2026-12-27 未签名发布准备：第三方许可随包/文档实体化/发布说明
- 决定：不买开发者账号，不签名不公证，未签名发布，右键打开说明写进 RELEASE_NOTES.md；DMG 打包与 GitHub Release 步骤见 docs/RELEASE.md。
- 第三方许可：新增 licenses/THIRD_PARTY_NOTICES.md + licenses/GPL-3.0.txt（mihomo v1.19.35 与 geo 数据 GPL-3.0、固定 commit/哈希），tauri.conf.json resources 加入 LICENSE/RELEASE_NOTES/licenses，打包后在 Contents/Resources/。
- 文档断链：docs/engineering 01/04/05/06/07/08/09 与 docs 两篇原为工程外符号链接，实体化入仓加历史标注，相对链接全量核对无断链；旧符号链接移废纸篓可恢复。
- Git 准备：VM 模拟 git add 77 文件，无备份/状态/密钥/内核混入；Mac 本地提交与推送需用户终端执行（命令见 docs/RELEASE.md）。
- 验证：Node 测试 90 项 89 过 1 跳过 0 失败（新增未签名发布契约测试）。未打包、未真机、未签名公证（按决定不做）；真机接管/TUN 零密码/长测仍未验。

## 2026-12-27 strip_terminal_env_block 测试引用编译失败
- 现象：cargo test 报 cannot find function `strip_terminal_env_block`（app.rs 测试四处）。根源：清 warning 时删了包装函数，核对漏了 #[cfg(test)] 测试调用。修复：proxy_system.rs 恢复 #[cfg(test)] 包装（转调 strip_terminal_env_block_except 空 preserve），正式构建不编译、不产生 dead_code 警告。备份 proxy_system.rs.bak-20261227-testwrapper，已同步 Mac 并回读确认；Mac 重跑打包命令验证。

## 2026-12-27 审计缺口前四项修复 + Git 收尾
- 配置合并漏 tunnels/合并键 <<：加入黑名单，保存递归拒绝、已存配置递归剔除、权威回填兜底删除。
- 运行时 geo 未校验：geo-auto-update 关，geo-update 不再联网下载 latest，固定 SHA-256 复检/恢复包内副本，写配置前复检。
- TUN 助手自检恒异常：diagnostics 期望 v4 与助手 v5 不一致，同步 v5。
- 热更新白名单泄露面大：18→8 低敏通道，原始日志/诊断/连接/规则/出口IP/本机网络只许打包界面；state 不再下发 globalMerge/globalScript/kernelConfigOverride 原文；devUrl 5174 口径统一。
- Git 收尾：.gitignore 补 *.bak*/备份目录/状态密钥文件，工程文档口径更新 ClashMimoV1，日志页 V2 文案修正。备份 *.bak-20261227-auditfix。Node 全量 89 项 88 过 1 跳过；Rust 编译/打包/真机未验（VM 无 cargo）。

## 2026-12-27 清两个编译 warning
- probe_network.rs:129 `let mut get` 去 mut（闭包不改捕获）；proxy_system.rs 删除未用包装函数 strip_terminal_env_block（调用方都用 strip_terminal_env_block_except，核对无引用）。备份 *.bak-20261227-warnings。Mac 重跑打包命令验证 warning 消失。

## 2026-12-27 Rust测试 stale_core_pid_match 正例路径写错
- 现象：cargo test 68过1失败，stale_core_pid_match_only_accepts_own_mihomo 断言 is_own_core_cmdline(".../VueClashMimoV1/mihomo -d /Users/x/App/v2") 为真。根源：函数精确锚定 `-d <数据目录>/mihomo`（真实启动形态，数据目录改名后仍 VueClashMimoV1），测试正例 -d 写成无关目录，函数拒绝是对的，断言写错。修复：正例改真实形态（普通内核+root助手内核两条），原错误形态改负例。备份 app.rs.bak-20261227-stalepid。VM 独立抽取函数+全部断言 rustc 运行全过；VM 全量 cargo test 跑不了（Linux缺gdk-3.0、darwin交叉缺macOS编译器），Mac 重跑打包命令验证。

## 2026-12-27 core_tun.rs:308 编译错误 secure_path 引号未转义
- 现象：prefix `sbin` is unknown / expected `,` found `/`。根源：format! 字符串内 secure_path="..." 双引号未转义，字符串提前结束。修复：改 \" 转义，备份 core_tun.rs.bak-20261227-quote，同步 Mac。VM 无 cargo 未跑 cargo check，Mac 重跑打包命令验证。

## 2026-12-27 VM全量npm test修到全过（88项87过1跳过0失败）
- 工程同步VM组装跑全量，初79过8失败，逐个对齐：fault-isolation补runState、并行还原文案、死快照断言改previous_proxy_restorable、关闭只处理文案、租约判断新写法、IPC文档补connections/close-connection、终端备份新写法、run_snap改snapshot_with。改tests/unit.test.mjs、tests/fault-isolation.test.mjs、docs/engineering/02_IPC_API_CONTRACT.md并同步回Mac，备份.bak-20261227-vmfix。

## 2026-12-27 测试正则残留三处（506/704/1050）
- 根源：源码已改（rollback 新增 previous、权威字段抽常量、终端读 rc 改 match 跳过），测试正则未同步；1050 全文 doesNotMatch 被 traffic.log 读取同名变量误伤。修复：三处断言对齐源码，1050 收窄到 set_terminal_env 函数体并加失败跳过断言；全量搜旧名/旧端口无残留。备份 tests/unit.test.mjs.bak-20261227-regexalign，语法通过，完整 npm test 需 Mac 重跑。

## 2026-12-27 app.rs 拆分核对：lock_data 零调用（data 域未真正拆出）
- 核对结论：app.rs 业务已拆完 15 个 app_parts 领域模块（include 同模块展开，行为不变，清单见 README 同日条）；Shared 四把领域锁 data3/runtime13/stats9/ui13 字段齐全，SharedState=Arc<Shared>，无 Arc<Mutex<Shared>>、无旧裸字段访问，lock/lock_recover 锁序同为 data->runtime->stats->ui；shared.lock() 全锁仅剩 bridge/ipc_dispatch/state_persist 的 fail-closed/跨域快照（dispatch 入口、state 查询、状态提交/恢复、panic 回滚快照），属设计保留、非单锁残留。
- 发现的问题：lock_data 定义了却零调用——data 域热路径仍全锁四域，且私有未用函数会触发 dead_code 警告，与「四锁完整」口径不符。修复：纯 data 读 state_port 改 shared.lock_data()，返回值与行为不变；lock_runtime/lock_stats/lock_ui 调用数 57/5/16 不变。
- 防回归：tests/unit.test.mjs 四锁断言强化（include 15 清单/顺序+磁盘对应、四锁字段/字段数、双全锁锁序、四单域锁定义且各有真实调用、state_port 只锁 data、无裸字段、shared.lock() 文件白名单）。备份各 `.bak-20261227-splitverify`。VM 独立抽取新用例 1/1 通过、语法检查通过；完整 npm/cargo/打包/真机未跑（VM 无 cargo、Mac 无终端权限），打包时在 Mac 验证。

## 2026-12-27 TUN 助手专项审计（sudoers/只认本app配置/路径穿越/命令注入）已修复 v5
- 问题：①sudoers 用户名取 `$USER` 环境变量，可伪造为 `ALL` 写进 sudoers，变成全体本地用户免密 root 助手；②助手认领/停止用子串 `VueClashMimoV1/mihomo` 匹配命令行，任意 root 进程命令行含该子串（如编辑器打开本应用配置、其他用户同名应用内核）会被误认领/误杀；③脚本裸 `cat`/`rm` 依赖 PATH，参数个数不校验；④只校验数据/配置/日志三级目录，home/Library/Application Support 父目录符号链接可把 root 内核配置目录引到别处，`config.yaml` 本身符号链接不校验，home 含空格被 awk 截断；⑤旧助手 v1/v2 带路径参数协议仍保留（调用方可传任意可执行文件/目录），v4 旧助手在 TUN 关时仍以 root 常驻；⑥Rust 残留回收 `is_own_core_cmdline` 同为子串匹配可误杀。
- 修复：助手 v5（详见 README 同日条）：sudoers 精确三子命令 + Defaults env_reset/!setenv/secure_path，用户名只认 `id -un` 且拒绝 root/ALL；固定 PATH/umask、参数恰为 1、绝对路径命令；逐级父目录+config.yaml 属主/符号链接/组其他可写校验，home 拒绝 `..`；认领/停止/回收精确锚定 `<内核> -d <本用户配置目录>`；删旧带参协议，TUN 关时旧助手不 root 常驻、开 TUN 升级输一次密码。前端拆 EditorModal + styles/app.css（行为不变，逐字搬移）。备份 `.bak-20261227-tunhelper5`/`-appsplit`。VM 模拟验证通过（脚本语法、visudo、精确匹配、符号链接/ALL/root/注入拒绝、SFC 编译）；未打包未真机验证，升级后首次开 TUN 需输一次管理员密码属预期。残余：root 内核解析本用户可写配置为设计取舍；应用未签名公证，安装助手前须确认应用来源。

## 2026-12-27 终端注入残留 47617 + 退出不还原接管前配置
- 根源：退出 cleanup 只并行关系统代理/停内核，终端注入靠 stop_system_proxy_only 顺带清，线程失败/8 秒超时就残留 .zshrc/.bashrc 的 47617；标记块缺 END 时旧剥离直接放弃残留；只剩签名行认不出；读 rc 失败按空文件覆盖有截空风险；关 TUN 不核对注入；启动不核对残留；接管前系统代理/bypass/终端行无快照，关闭/退出只关闭不还原，TUN 意愿落盘导致下次启动自动恢复。
- 修复：见 README 同日条。退出先同步清终端、TUN 置关落盘、系统代理按租约快照还原接管前原值（死端口只关闭）；关系统代理无条件清终端注入并还原接管前终端行；关 TUN（系统代理未开）清注入；启动按接管状态刷新/清残留。备份 .backup-20261227-terminal/。Rust+JS 测试新增覆盖。未打包、未真机验证。

## 2026-12-27 应用改名 ClashMimoV1（非 bug，身份变更记录）
- productName/title/index title/App.vue 文案统一 ClashMimoV1，产物 ClashMimoV1.app；package/Cargo name 改 clash-mimo-v1，lib 改 clash_mimo_v1_lib。数据目录 VueClashMimoV1、identifier com.guoyuan.vueclashmimo.gptv1、端口、GitHub 仓库名均不变，避免丢订阅/设置。
- 注意：改 Cargo package/lib 名后首次打包会全量重编 Rust；桌面旧 VueClashMimoV1.app 不会被新包覆盖，需手动删除，Cmd+Q 旧版再开新版。备份各文件 .bak-20261227-rename。未实际打包、未真机验证。

## 2026-12-27 TUN 设置（参考 ClashVerge 参数）
- 设置页新增「TUN 设置」：堆栈 System/gVisor/Mixed/MIPS（默认 Mixed）、DNS 模式 Auto/Disabled/Native/Hijack（默认 Hijack）、虚拟网卡名称自定义（默认 utun）、自动设置全局路由开、严格路由关、自动选择流量出口接口开、DNS 劫持 any:53、MTU 1500。
- 保存走 settings 通道逐项白名单校验（网卡名/MTU 576–9000/DNS 劫持 host:port），非法报错不保存；保存后热重载内核配置。
- 配置生成 infra_config 读 state.tunSettings，非法值回落默认。DNS 模式映射：Hijack/Auto 劫持 any:53，Native 不劫持，Disabled 关内核 DNS 且不劫持。
- 备份：各文件 .bak-20261227-tunsettings。测试新增 TUN 参数断言。未真机验证：MIPS 堆栈内核是否支持、改参数后 TUN 实际接管。

# ClashMimoV1 错误日志

## 2026-12-27 系统代理关闭慢、TUN 要密码
- 根源：关闭串行 9 次 networksetup（读3+关3+回读3）；本机未装 gptv1 助手（只有旧 V2 助手），首次 TUN 必须授权安装，且旧逻辑内核哈希不同会重复要求授权。
- 修复：三协议并行读/并行关；v4 助手已装且 sudo 免密可用时沿用已装 root 内核，不再重复弹密码；取消授权文案说明首次一次、以后零密码。备份 proxy_system.rs.bak-20261227-closefast、core_tun.rs.bak-20261227-helper。需打包真机验证。

## 2026-12-27 TUN 测试正则未同步乐观更新
- 失败：tests/unit.test.mjs:125 TUN/系统代理开关均不弹确认框，断言仍匹配 call('tun', !tun.value)，源码乐观更新已改为 const prev = tun.value 后 call('tun', !prev)。
- 修复：断言同步为 /call\('tun', !prev\)/。备份 tests/unit.test.mjs.bak-20261227-tunprev。完整 npm test 需 Mac 重跑打包命令验证。

## 2026-12-27 系统代理开关点击2-3秒没反应
- 根源：toggle/toggleTun 先 await 后端调用、再 await 全量 refresh，running/tun 状态最后才变，开关动画被后端串行验证+刷新阻塞。
- 修复：乐观更新，点击立即改 running/tun 并动画，后端异步确认，refresh 不阻塞反馈；失败回滚原状态并红字 toggleError。开关过渡改 .18s 弹性。备份 src/App.vue.bak-20261227-optimistic。
- 注意：热更新界面只读，开关通道 FORBIDDEN；本修复需重新打包进打包界面才生效，未真机验证。

## 2026-12-27 Shared 拆锁编译错误 7 处
- E0308 &bool：log_and_threads.rs 两处、hot_update.rs 一处 `if &...lock_runtime().quitting` 去 &。
- E0070 赋值左值：node_switch.rs `&shared_err.lock_stats().node_switching = false`、app.rs 测试 `&s.lock_runtime().quitting = true` 去 &。
- E0499 traffic.rs 双重可变借用：finalize_traffic 内改局部 traffic_dirty 标志，借用结束后回写 sh.stats.traffic_dirty。
- 备份：五文件 *.bak-20261227-sharedfix。回读核对完成；完整 cargo test 需 Mac 重跑打包命令验证。

## 2026-12-27 继续优化（文档/globalScript/LICENSE/CSP/内存证据/Shared拆锁）
- 文档口径：README 顶部新增当前口径（V1/1.0.0/47617 端口组/数据目录/只打 .app），安全项5 热更新端口 46619 更正为 47638；历史 V2 记录保留并注明不代表当前身份。
- globalScript：mihomo 不执行，删除界面「全局扩展脚本」入口；旧文本保留不生效，后端通道保留兼容。
- LICENSE：新增 MIT（应用代码），第三方内核/geo 按各自许可。
- CSP：tauri.conf.json csp 由 null 改为白名单（自身/热更新47638/开发5174/api.github.com），object-src none。需打包真机验证界面不空白、检查更新可用。
- 内存证据：新增 scripts/measure-memory.sh，测 App+内核 RSS；未真机测，不宣称 <100MB。
- Shared 拆锁：单一 Mutex<Shared> 拆为 data/runtime/stats/ui 四把领域锁，锁序 data->runtime->stats->ui，跨域 lock_bg 全锁保持原子性，单域热路径 lock_runtime/lock_ui/lock_stats 只锁一域；中毒恢复与 dispatch fail-closed 保留。VM 领域锁独立编译测试通过，整包 cargo check 因缺 gdk-3.0 未跑，需 Mac 打包验证。
- 备份：.backup-20261227-optimize/（README/BUG_LOG/src/tests/rust-src/tauri.conf.json）。
- 未验证：打包、真机点击/接管/TUN升级/长测、GitHub、签名公证。


## 2026-12-27 启动页不隐藏
- 现象：App 只显示“应用界面正在启动”基础窗口。根源：index.html 的 #startup-fallback 默认可见，src/main.js mount 成功后从未隐藏，失败分支才显式显示。修复：mount 成功后 hidden=true，启动自检失败重新显示，启动异常保持显示。备份 src/main.js.bak-20261227-startup。热更新同步数据目录 renderer-dist，assets 先 index.html 后，入口 JS 语法检查通过。未真机验证，需 Cmd+Q 重启 App。

## 2026-12-27 两个 Rust 测试失败
- public_ip_classification：is_public_ip 只拦 198.18/19，身份隔离后本版 fake-ip 为 198.20.0.0/16，198.20.0.1 被判公网。修复分类逻辑加 198.20 非公网（订阅 SSRF 同步拦截），备份 probe_network.rs.bak-20261227-fakeip20。
- single_instance_handshake：源码握手标签 SINGLE_TAG=ClashMimoGPTV1，测试仍写 ClashMimoV1。测试对齐源码标签，备份 app.rs.bak-20261227-handshake。

## 2026-12-27 probe_network.rs 编译错误
- E0599：Url 无 port_or_known_port 方法，改 port_or_known_default。E0277：ValidatedSubUrl 未实现 Debug 导致测试 unwrap_err 失败；手动实现 Debug 脱敏，只显示 host 与 pinned_count，不打印含 token 的完整 URL。备份 probe_network.rs.bak-20261227-port-debug。

## 2026-12-27 state_persist.rs 括号残留
- 编译错误 unexpected closing delimiter（262行）：身份隔离删种子逻辑时残留 `recovered = from;` 和多余闭合括号。已删除两行，备份 state_persist.rs.bak-20261227-brace；括号计数 93/93 配平。

## 2026-12-27 测试 fake-ip 断言同步
- tests/unit.test.mjs:193/195 仍断言旧 fake-ip 198.19，身份隔离后源码为 198.20.0.1/16，断言同步为 198.20；备份 tests/unit.test.mjs.bak-20261227-fakeip。

## 2026-12-27 身份隔离

- 问题：GPT 版仍叫 VueClashMimoV2，identifier、版本、数据目录、端口与现有 V2 相同，直接打包会覆盖并共用数据。
- 修复：改名 VueClashMimoV1 / ClashMimoV1，版本 1.0.0，identifier com.guoyuan.vueclashmimo.gptv1，数据目录 VueClashMimoV1，端口组 47617/19092/1055/47618–47637/47638/47639，fake-ip 198.20 段；助手、sudoers、自启、终端标记、localStorage 独立；删除首次启动从旧目录复制订阅的种子逻辑。
- 备份：~/Desktop/VueClashMimoGPT-backup-20261227-1009-identity。
- 状态：未打包，等待用户确认；真机未验证。

---

## 2026-12-21 V2 首版移植记录

- 背景：Electron 版运行时约 336MB，用户要求用 Clash Verge 同款 Tauri 技术栈重做一版叫 V2，
  保留全部功能与界面。
- 移植方式：Vue 界面 App.vue 原样复用，后端 main.js 逐项移植 Rust；
  IPC 通道名/参数/返回形状保持一致，界面只改四处 Electron 专有代码：
  1. traffic.log 的 file:// fetch 改 Rust `read-traffic-log`/`traffic-log-size` 通道；
  2. 热更新轮询删除（Tauri 无外部 renderer-dist 热更新），关闭动画改 Rust 拦截
     CloseRequested 发 `close-requested` 事件，界面播 240ms 动画后调 `hide-window`；
  3. 系统代理冲突/TUN 说明的原生 dialog 改界面 confirm（冲突时后端返回 `CONFLICT:` 前缀，
     界面确认后调 `toggle-force` 接管）；
  4. 剪贴板读改 Rust `read-clipboard`（pbpaste），写仍走 `copy-text`（pbcopy）。
- Tauri invoke 拒绝时返回字符串而非 Error，桥接层统一包成 Error，
  否则界面 e.message 为 undefined、真错误看不见。
- 数据目录与 V1 相同并扫描全部旧名目录恢复订阅，V2 打开即有原订阅。
- 已知差异：localStorage 域名变化，timeoutCounts 与代理 IP 缓存不迁移
  （Timeout 节点会先显示、测一次后重新隐藏；IP 会重查一次），不影响订阅与流量账本。
- 验证状态见 README；真机打包/内存占用待用户 Mac 实测。
- 2026-12-21 交付前复查：打包目标去掉 dmg（只生成 .app，避免 dmg 步骤失败拖垮整包、多等时间）；
  README 打包命令改为一条：自动检测/安装 Rust 并在同一终端 source cargo env，
  避免装完 Rust 当前终端找不到 cargo。前端 npm run build 复查通过；
  真机打包/内存仍未验证，不能宣称已低于 100MB。
- 2026-12-21 真机首次打包编译失败：`error[E0382]: the type Arc does not implement Copy`
  （1 error + 4 warnings）。根源：`shared_event`（Arc）被 move 进 `on_window_event`
  闭包后，又在 `.run(...)` 闭包里用；Arc 不是 Copy。修法：给 run 闭包单独
  `let shared_run = shared.clone()`。4 个 warning 一并清掉：未用导入 AtomicBool、
  `let mut add` 多余 mut、`#[allow(unreachable_code)]` 写在 json! 宏调用上不生效
  （改先绑 let 再返回）。为什么交付前没查出：VM 缺 Linux GTK/WebKit，
  当时用 Tauri stub 做类型检查，stub 闭包签名与真 Tauri 不同，move 语义没暴露；
  stub 检查不能代替真目标检查。复现/验证方法（已实测）：VM 里
  `cargo check --target aarch64-apple-darwin --all-targets`，C 依赖（ring、
  objc2-exception-helper）用假 cc 脚本生成空 .o 绕过 macOS SDK 缺失，
  `core/mihomo-darwin-arm64` 临时放空占位文件满足 tauri-build 资源校验（查完删除），
  即可在 Linux 上复现真机 Mac 的 Rust 编译错误。修复后该检查 exit=0、0 warning；
  真机重新打包结果待用户确认。

## 2026-12-21 V2 与 V1 共用端口/数据导致开关同步

- 现象：V1 开代理 V2 也显示开、关也同步；两版端口一样、数据一样。
- 根源：V2 移植时图省事共用了 V1 数据目录（proxy-app/proxy-app）和整组端口
  （44617/19090/1053/44618起），系统代理都写 127.0.0.1:44617，
  所以读的是同一个系统开关、同一份 state.json，看起来像同步；两内核还会抢端口。
- 修法：V2 独立数据目录 ~/Library/Application Support/VueClashMimoV2；
  独立端口组 45617/19091/1054/45618-45637，fake-ip 198.19 段；
  终端注入标记 vueclashmimo-v2、开机自启 label .v2、localStorage 键加 v2 前缀；
  混合端口校验拒绝 V1 与 V2 自身基础设施端口。
  订阅 URL 不动：V2 state 不存在时只从 V1 复制 subscriptions（含 url/raw），
  不搬端口/模式/节点/TUN/规则/流量；V2 state 存在后永不回扫 V1。
- 系统代理是 macOS 唯一一份，两版不能同时当系统代理：V2 看门狗改为
  系统代理指向别的软件时不抢（避免和 V1 看门狗每 5 秒打架），被关掉才恢复自己的；
  接管走原有冲突确认。TUN 同理只能一版开。
- 验证：cargo check --target aarch64-apple-darwin --all-targets exit=0；
  npm run build 通过。真机双开/打包待用户确认。

## 2026-12-21 品牌名变长可能超边框
- ClashMimo→ClashMimoV2 后原 42px 图标+19px 字放不下。改为图标36px/字16.5px，≤1080px 32/14.5，≤960px 28/12.5，品牌 div width:100%+overflow:hidden。Electron 实测 1120/960 两档均不溢出、文字完整；真机打包后待确认。

## 2026-12-21 V2 改界面还要打包（没热更新）
- 现象：V1 改界面热更新，V2 改个左上角名字还要重新打包，用户明确要求记住热更新。
- 根源：Tauri 界面编译时嵌进 .app，之前没做 V1 那套桌面源码 renderer-dist 加载+监听刷新。
- 修法：Rust 后端内置 127.0.0.1:46619 静态服务器托管 ~/Desktop/VueClashMimoV2/renderer-dist，
  启动导航到该 origin，2 秒轮询 index.html mtime+size，变化后等 600ms 自动导航刷新；
  capabilities remote urls 只放行该本地 origin，服务器校验 Host、拒绝 .. 穿越；
  桌面 dist 不存在/端口起不来退回包内界面并写日志。46619 加入混合端口禁用名单。
- 验证：cargo check --target aarch64-apple-darwin --all-targets exit=0（假 cc+内核占位，查完删除）；
  前端 npm run build 通过；静态服务器抽出独立编译实测：index/js 200+MIME 正确、
  路径穿越 404、坏 Host 403。真机打包后热刷新待用户确认（本次需打包一次，之后界面免打包）。

## 2026-12-21 V2 首页闪烁 + Command bridge not allowed by ACL
- 现象：打包热更新版后首页一直闪，红字 `Command bridge not allowed by ACL`；错误没进 error.log（当时根本没有 error.log，只有 core.log）。
- 根源一（ACL）：热更新把窗口导航到 http://127.0.0.1:46619，Tauri 把它当远程 origin；Tauri 2.11+ 对远程 origin 的自定义命令做 ACL 检查，bridge 没声明权限就全拒。之前只在 capability 里写了 remote urls + core:default，漏了自定义命令本身的放行。包内界面（tauri://）不触发，所以打包前看不出来。
- 修法一：build.rs 用 AppManifest::commands(&["bridge"]) 声明命令生成 allow-bridge 权限，capabilities/default.json permissions 加 "allow-bridge"，remote 仍只放行 127.0.0.1:46619。VM cargo check 后 gen/schemas/acl-manifests.json 已含 allow-bridge。
- 根源二（闪）：界面 3 秒轮询 refresh，call() 每次先 err='' 再失败写回红字，错误行一清一现带布局跳动；热更新签名看 mtime+size，同步 touch 也整页重载。
- 修法二：call() 成功才清 err、同错不重复赋值；refresh 连续失败退避 3→6→12→上限15 秒；热更新签名改 index.html 内容哈希，内容不变不重载。
- error.log：后端 level=error 日志、bridge 通道失败、界面回传错误（client-error 通道，含未捕获异常/Promise 拒绝）统一追加写 ~/Library/Application Support/VueClashMimoV2/logs/error.log，只追加不覆盖，同错 60 秒去重；日志页显示该路径。ACL 被拒时 bridge 进不去、界面回传也发不出，所以 ACL 必须先修好，error.log 才能收到界面错误。
- 验证：前端 npm run build 通过；cargo check --target aarch64-apple-darwin --all-targets exit=0、0 warning（假 cc+内核占位，查完删除）。真机需打包一次（build.rs/capability/Rust 都是后端），之后界面热更新；真机首页不闪、error.log 有内容待确认。

- 2026-12-21 内核占用/红框：V2 打开软件不再自动起内核（系统代理/TUN 都关时闲置零占用），关系统代理且 TUN 关时停内核释放；V1 接管时 V2 看门狗让出并停内核；点开 V2 且系统代理原指 V1(44617) 直接接管不弹确认不失败。首页红色错误框删除，错误只追加 V2 独立 logs/error.log。首次启动只从 V1 复制订阅 URL（不复制 raw/名称/设置/日志），V2 自己下载节点；工程/数据/日志/端口/localStorage 与 V1 全分开。

## 2026-12-21 版本号/检查更新/DMG
- 此前有版本号但界面不显示、无检查更新、V2 只打 .app 无 DMG。现界面显示 v2.0.0，手动检查更新查 `guoyuan96/VueClashMimoV2` Releases（私有/无 Release 时 404 如实提示），DMG 配置补齐。单测补版本号比对与 404/新版/最新版判定（假 fetch）。

## 2026-12-21 首页空白同源 bug（mode 未声明）
- 与 V1 同一处：`watch(err, v=>logErr(v)), mode = ref('rule')` 截断 const 声明，setup 抛 ReferenceError 整页空白。已改为 watch 独立一行 + `const mode = ref('rule')`，前端 build 过。

## 2026-12-21 V2 首页空白详细复盘（与 V1 分开记录）
- 现象：用户打开 V2 安装包同样空白，用户已把 V2 从「应用程序」删除。桌面上还有 VueClashMimoV2.app，但那是 19:28 打的包，早于 19:30 的修复同步，包内仍是空白版；源码修了不等于已装的 App 修了，必须重新打包。
- 根源（与 V1 同一处代码、但本版单独记）：V2 界面是从 V1 复制适配的，删红色错误框时同一行被改坏：`watch(err, v=>logErr(v)), mode = ref('rule'), sub = ref(null), ...`。原来行首的 `const` 一次声明 mode/sub/subs 等一串变量；`const` 被 watch 插入挤掉后，逗号从「继续声明」变成逗号运算符，整行变成给一串未声明变量赋值。
- 为什么整页空白：Vue 组件编译为 ES 模块、严格模式，给未声明变量赋值直接抛 `ReferenceError: mode is not defined`；这行在 setup 阶段，setup 抛错则组件挂载中断、模板不渲染，整页空白。注意这与之前 V2 的 ACL 报错/首页闪烁不是同一个问题：那次界面能渲染、是 bridge 被 ACL 拒；这次是 setup 根本没跑完。
- 为什么构建和单测都没测出来：这行语法合法（逗号运算符），Vite/Tauri 打包只转译打包、不执行 setup，build 照样过；V2 当时的测试是前端 update-check 纯函数单测加 Rust cargo check，没有一条真正挂载渲染过 App.vue、也不查控制台，所以全过也发现不了。单测过不等于界面能打开。
- 修复：`watch(err, v=>logErr(v))` 独立成一行（App.vue:389），下一行恢复 `const mode = ref('rule'), sub = ref(null), ...`（App.vue:390）；前端 build 通过，构建产物含「系统代理」，修复已同步桌面源码 renderer-dist（assets/index-BwtL97Q_.js，19:30 同步）。
- 防再犯：V1 已加禁止该写法的回归单测；V2 还应补同样的回归检查，并把「真渲染一遍看 DOM+控制台」作为界面交付前固定步骤（此项待补，不算已完成）。
- 未验证（不能算真机修好）：需用户先 Cmd+Q 退出旧 V2 后重新打包（cd ~/Desktop/VueClashMimoV2 && npm install && npm run pack && cp -R src-tauri/target/release/bundle/macos/*.app ~/Desktop/ && open ~/Desktop/VueClashMimoV2.app），DMG 在 src-tauri/target/release/bundle/dmg/，拖进「应用程序」安装；真机打开确认首页显示、活动监视器内存数，回报后才算 V2 空白关闭。

## 2026-12-21 空白页防再犯落地（启动自检/渲染测试/全局弹框）
- 上一条留的待补项本次补齐：V2 新增 `npm run test:render`（scripts/render-test.mjs + render-test-electron.cjs）。V2 无 Electron 依赖，借 `../proxy-app/node_modules/.bin/electron`（依次回退 CameraTool/DJIMicTool/QzoneTool/$ELECTRON_BIN，Linux 无 DISPLAY 用 xvfb-run）真加载 renderer-dist、真挂载 Vue，断言 DOM 含 ClashMimoV2/系统代理/当前节点、#app 有子元素、启动自检 ok、无 ReferenceError/SyntaxError/is not defined 类致命错误、无全局错误弹框。非 Tauri 环境 bridge 必然失败（__TAURI_INTERNALS__ 不存在）：这类业务错误容忍计数，实测界面照常渲染不空白（正文 246 字），不把 bridge 失败误判空白、也不放过真空白。
- 单测补 2 条回归（共 9 条）：禁止 `watch(err...), mode =` 截断 const 的写法且必须有 `const mode = ref('rule')`；main.js 必须含 errorHandler/全局弹框/启动自检/client-error/unhandledrejection。
- 全局错误弹框（src/main.js）：入口 try/catch mount + Vue errorHandler + window error（资源加载失败只写 log）+ unhandledrejection + mount 后启动自检（查 #app 内容/品牌名，结果挂 window.__CLASHMIMO_V2_SELF_CHECK__）。全局/致命错误 DOM 弹框显示真错误（textContent 写入、可关闭、同错 60 秒只弹一次）并回传 client-error 写 error.log；业务错误（bridge 通道/事件监听失败、订阅/内核/代理 IP）只写 error.log 不弹框，首页红错误框不恢复。Electron 实测：抛 ReferenceError 弹框显示，抛「通道 state 失败」不弹框。
- 附带修：reportError/window.api.on 回传时 Tauri invoke 在 bridge 进不去（ACL/非 Tauri）时会同步抛 TypeError 而非 rejected Promise，原来 `.catch` 接不住会二次抛错；现 try/catch 静默，不递归报错。
- 验证：npm test 9/9 过；npm run build 过（assets/index-BeNkTl43.js）；npm run test:render PASS（借 proxy-app Electron）。Rust 未改，本次界面改动热更新即可；但此前空白修复仍需用户 Cmd+Q 后重新打包一次才进已装 App，真机打开确认+内存数待回报，不算真机已修好。

## 2026-12-21 订阅有节点、节点页无节点（隐藏规则 + 误记 Timeout + 无单实例锁）
- 现象：用户问订阅里有节点、节点页却看不到节点。
- 根源一（隐藏无账目）：Timeout 一次就隐藏、>500ms 慢节点隐藏，且不管系统代理开没开、
  历史记录也直接隐藏；全藏时界面一片空白、不显示藏了多少/为什么，看起来像订阅丢了。
- 根源二（误记 Timeout）：后端 delay_one 把任何失败都返回 0——内核没起来、端口冲突
  （多开实例抢 45617/19091）、内核中途退出、接口连不上，全被当节点 Timeout 写进
  delays + 持久化 timeoutCounts，全部节点被藏；真实错误也没单独写日志。
- 根源三（无单实例锁）：V2 没有单实例限制，多开时第二实例内核抢端口失败，
  正好触发根源二把节点全藏。
- 修法（用户纠正规则）：隐藏只在系统代理/TUN 开启且本轮测速后生效，代理关全部显示；
  开代理/TUN 自动测全部节点。隐藏规则抽到 src/node-visibility.js 纯函数单测；
  节点页搜索行+分组头显示已隐藏数（Timeout/慢分开），全藏显示原因。
  后端测速分类 classify_delay_response：传输失败/404/400/回包无 delay = 基础设施失败，
  不进结果表、不写 delay/历史判定、不隐藏，真实错误写 error.log；
  起内核前查混合/控制/DNS 端口占用报明冲突，内核刚起就退出立刻报错不等 20 秒。
  单实例：查过离线 Cargo 缓存无 tauri-plugin-single-instance，std 等价实现
  （127.0.0.1:46620 握手聚焦已有窗口、第二实例退出），不新增依赖、Cargo.toml 不动。
- 验证：npm test 16/16（含代理关全显示、开代理未测全显示、测后隐藏计数对账、
  全藏原因、基础设施失败不写 delay/Timeout/tested）；npm run test:render PASS；
  cargo check --offline --target aarch64-apple-darwin --all-targets exit=0、0 warning
  （假 cc + 内核占位文件，查完已删占位）。宿主机 cargo test 因 VM 缺 GTK 跑不了，
  Rust 单测靠 aarch64 --all-targets 编译通过，真机打包后跑。
- 未验证：真机重新打包后双开聚焦、开代理自动测速隐藏、关代理全显示，待用户实测；
  本次不打包 DMG。

## 2026-12-21 20:54 V2 订阅有 39 个节点、节点页却空（chunked 按字符解码）
- 现象：真机订阅页 Ghepler 39 个节点，节点页「0 个可用节点 / 还没有订阅节点，先去订阅页导入」，首页「暂无节点」；内核运行中、系统代理未开。error.log 无 proxies 报错（静默失败）。
- 根源：Rust `http_local_status` 解 chunked 时用 `chars().take(size)`——chunk 大小是字节数，节点名含中文/emoji 时按字符取多读，后续 chunk 全部错位；`/proxies` 大响应 JSON 解析失败变 `{raw}`，前端 `p.proxies` 为空把分组清空。`proxy_get`（查代理 IP）有同一处写法。
- 修复：新增 `decode_chunked(&[u8])` + `parse_http_response` 全程按字节切，两处共用；`proxies` 通道回包无 proxies 对象时记 error.log 并回静态节点兜底；前端回包为空且订阅有节点时不清空已有分组。
- 验证：JS 单测 17/17（新增回归锁三处）、vite build、render PASS；新解码函数抽出独立 rustc 跑中文+emoji chunked（切在多字节字符中间）完整拼回。VM 缺 mac 交叉 C 编译器，`cargo check --target aarch64-apple-darwin` 在 ring 的 cc 步骤失败（环境问题，非本次代码）；真机需打包一次（Rust 主进程改动）后验节点页。

- 2026-12-21 V2 种子路径兼容 V1 新目录：V1 数据目录由 proxy-app/proxy-app 双层统一为 VueClashMimo 单层，seed_subscriptions_from_v1 原只读 `<旧名>/proxy-app/state.json`，新装 V2 会读不到 V1 订阅 URL。修复：每旧名先读直接 state.json、再兜底嵌套旧路径。未验证：本机无 cargo，cargo check 未跑；真机打包后删 V2 state 首开验证种子（或新装验证）。

## 2026-12-21 日志看不懂/时间不像最新
- 现象：用户不知道错误提示在哪、日志时间不像最新、core.log 全级别混、traffic 时间不对。
- 根因：日志页默认旧在上新在下；界面没标注 core/error/traffic 分工；traffic.log 每小时整点才追加上一小时，文件时间必然滞后且界面没说明。
- 修复：默认最新在上（按钮显示当前排序）；日志页三行分别标注 core 全级别/error 只错误/traffic 每小时追加及各自路径；订阅页 traffic.log 行显示已记到整点与下次追加整点。纯界面改动，热更新，不用打包。
- 验证：单测新增回归，vite build 通过。真机显示待用户确认。

## 2026-12-21 TUN 关掉不自动恢复系统代理（标注 03 核对）
- 现象：用户讲清 TUN 意义=临时强制接管学域名、关掉恢复系统代理后应用走系统代理命中规则；核对发现学习/规则持久化已有，但关 TUN 只在开 TUN 前系统代理已开时才恢复，没开就关完什么都不开；且关前最后一波连接（轮询 1 秒）没学就停内核，会漏域名。
- 修复：关 TUN 前先拉一次 /connections 学完最后一波并落盘（取消防抖）；关后只要有订阅就自动恢复系统代理（重启内核写入学到的规则生效+系统代理指向本版+终端注入+守护），恢复失败明说并记 error.log，不假报。原型图 03 标注与 README 同步写清流程。
- 验证：单测新增回归（V1 学 WhatsApp 域名成 PROCESS-NAME/DOMAIN-SUFFIX 规则+自动恢复源码断言；V2 同名源码断言）。主进程/Rust 改动需打包，真机 TUN 开关实测待确认。

## 2026-12-21 开代理内核启动失败处理
- 问题同 V1：先起内核后写系统代理不会断网，但失败界面不显示、写代理中途失败不回滚、无重试。
- 修复：ensure_core 瞬时失败 1 秒后自动重试一次（端口冲突/授权取消/内核缺失不重试，端口预检原有）；start_all 失败回滚系统代理（快照还原）+清终端注入+停闲置内核；开关下方浅红框显示失败原因。单测 20/20、vite build PASS；Rust VM 无 rustfmt/cargo 环境未编译检查。Rust 改动需打包一次，界面热更新。

// 2026-12-21 全量审计优化：P0 闲置轮询不再拉起内核（仅代理/TUN开时自愈）、测速/接管失败界面可见、UUID安全切片、系统代理缓存5s。

- 2026-12-21 GitHub 完整入库：二进制资产（brand-v2.png, src/cat.png, src-tauri/icons/32x32.png, src-tauri/icons/64x64.png, src-tauri/icons/128x128.png, src-tauri/icons/128x128@2x.png, src-tauri/icons/icon.png, src-tauri/icons/icon.icns, src-tauri/icons/icon.ico）以 base64 文本存 `assets/*.b64`，`node scripts/restore-assets.mjs` 还原并校验 sha256；`npm run pack` 自动先还原。fresh clone 可直接打包。

## 2026-12-21 22:59 TUN 打不开、不能正常上网
- 真机证据：error.log/core.log 全程无 TUN 记录；内核在跑、系统代理流量进 45617，但大量 dial PROXY context deadline exceeded（22:10-22:31），代理 IP 偶能查到（洛杉矶/日本）。V2 窗口未开，用户已切 Clash Verge。
- 根因：toggleTun/接管确认用了 window.confirm，Tauri WKWebView 不弹框直接返回 false，点击 TUN 静默返回，后端从未收到请求、日志无痕。
- 修复：应用内确认框 askConfirm（TUN/接管共用），window.alert 改 toggleError 可见提示；后端 tun 通道先记「TUN 开关请求」日志。单测新增回归。
- 未验证：真机点 TUN 弹确认框→管理员授权→utun 接管；上网超时需 TUN/节点复测，Clash Verge 同时开会抢系统代理/DNS，复测前先关 Verge。

## 2026-12-21 23:03 TUN 输密码后内核立即退出（真机）
- 证据：core.log 两次「TUN 内核已以管理员权限启动 pid=48347/48421」后紧跟 `nohup: can't detach from console: No such process`，无任何 mihomo 启动日志，20 秒控制口超时、重试后报立即退出。
- 根因1：osascript do shell script 无控制终端，macOS nohup 报错后直接退出，内核根本没跑（V1 抄来的写法）。
- 根因2：TUN 状态先落盘、等密码期间 core_pid=0，轮询误判内核不在并发再起第二个提权内核，弹两次密码抢端口。
- 修复：提权启动改 `/usr/bin/perl -e 'use POSIX qw(setsid); setsid(); exec @ARGV'` 脱离会话；start_core 加 core_starting 启动互斥，后来者等启动结束。单测 22/22。Rust 需打包真机验证。

- 2026-12-21 窗口太大：1120×740+侧栏210+菜单19.5px/52px。改980×660/176/16px/44px，卡片padding收紧，首页两列顺序不变。

- 2026-12-21 首页代理 IP/内核卡边框错位：两列 flex 比例不同且 660 高触发矮窗断点取消等高。改同一 CSS 网格行放置（IP/内核第 3 行），回归测试锁定。

- 2026-12-21 TUN 每次输密码、不能指纹：根因是每次 osascript 临时提权（该对话框只认密码、不给 Touch ID），而 Clash Verge 装了常驻特权助手（LaunchDaemon `/Library/LaunchDaemons/io.github.clashverge.helper.plist` + `/Library/PrivilegedHelperTools/` + IPC），装时授权一次、之后免密。修复：V2 首次开 TUN 时一次授权安装特权助手脚本 + sudoers NOPASSWD 规则（visudo 校验），之后开/关走 `sudo -n` 助手免密；助手校验内核名/配置目录/日志路径，pidfile 进程名含 mihomo 才 kill；安装取消直接报错不弹第二次，助手不可用回退旧输密码路径。助手脚本已 sh -n + 坏路径拒绝实测；Rust 需打包真机验证（首次装助手、第二次开 TUN 不弹密码）。

- 2026-12-21 TUN 端口冲突 45617/19091/1054（真机 23:15）：关 TUN 自动恢复系统代理失败、再开 TUN 也冲突。根因两处：① stop_core 对 root 内核只发 kill 不等退出，紧接着 ensure_core 起新内核，旧内核还在拆虚拟网卡占着端口；② 端口预检在特权助手复用/回收之前，App 重启后 pid 记录丢失的孤儿 root 内核占端口时永远报冲突、无清理路径。修复：stop 提权分支 wait_ports_free 最多 5 秒；start_core_inner 端口被占先 reclaim_stale_core（助手 sudo -n stop → lsof 找监听进程、命令行含 mihomo+VueClashMimoV2 才 kill，root 残留且助手不可用才提权杀已核实 pid），回收成功继续启动。单测 25/25；VM 无 cargo，Rust 需打包真机验证（关 TUN 自动恢复代理不再冲突、残留内核时开 TUN 自动回收）。
  - 真机日志时间线（core.log）：23:14:06 TUN 开启→特权助手安装→23:14:10 TUN 内核 pid=55304 以管理员权限启动成功（TUN 本身已通）；23:14:15 关 TUN→23:14:16.041 Mihomo shutting down→同一毫秒自动恢复系统代理报 45617/19091/1054 冲突；23:14:33–42 再开 TUN 四次报 45617/19091 冲突（旧内核未退净）；23:15:05 端口释放后普通内核才起来。修复后关 TUN 会等端口释放、开 TUN 先回收残留。

## 2026-12-21 23:16 TUN开成功不知接管/关报错冲突/再开又密码
- 真机日志：23:14:10 特权助手已安装、TUN内核管理员启动、[TUN] default interface en1；23:14:15关TUN，旧包不等端口释放就恢复系统代理，45617/19091/1054冲突；之后再开也冲突。助手其实已装好，之后本应零密码，冲突是残留/异步退出未等。
- 修复：stop等端口释放+启动前回收残留（上一轮）；本轮删掉启动/停止/回收三处 osascript 回退弹密码（只剩装助手一处，你机器已装好=之后零密码）；孤儿root内核pid丢失也能助手stop；TUN启动后验证接管：utun带198.18.0.1且默认路由走该utun，日志写「TUN 已接管数据包：虚拟网卡 utunX」，验证不到报错停内核不假成功。
- 验证：单测26/26，cargo check aarch64-apple-darwin通过。未真机验证，需打包后开/关/再开TUN确认零密码+日志接管行。

## 2026-12-21 TUN关闭恢复失败：内核正在启动中
- 现象：关TUN自动恢复系统代理报“内核正在启动中，请稍后再试”。
- 根因：start_core互斥等待者等到core_starting变false但内核没跑时直接报错，不接手启动。
- 修复：等待循环中一旦空闲就 claim core_starting 自己启动；仅等满120秒才报错。

## 2026-12-21 23:23 TUN关了杀内核丢包（对标Clash Verge源码修）
- Clash Verge源码：feat/proxy.rs toggle_tun_mode只patch enable_tun_mode；feat/effects.rs Tun=>[ClashConfig]（macOS不RestartCore）；executor ClashConfig=>update_config_in_patch热重载；core/service.rs特权服务常驻，内核始终root运行。系统代理是独立Effect，不随TUN杀内核。
- V2旧写法：关TUN stop_core杀root内核再ensure_core起普通内核，中间系统代理指死端口丢包、端口未释放冲突、恢复失败就没网。
- 修复：elevated内核运行中TUN开/关只write_config+PUT /configs?force热重载+接管验证，失败回滚配置不杀内核；普通内核开TUN才重启为root一次。未真机验证，需打包。

## 2026-12-21 抄ClashVerge 6条优化（状态机/事务/常驻/拆分/IPC/点测）
- 根因复盘：今晚 TUN 一串故障（confirm 静默、nohup、双启动、杀内核丢包、端口冲突、密码反复）源于缺 Clash Verge 三样纪律：RunState 单一事实源、配置事务回滚、内核常驻热重载。
- 修复：新增 runstate.rs（散落 desired_running/core_starting/core_stopping/core_elevated 全删，裁决 should_resident/tun_hot_reload_only/claim_start 一处）；config_tx.rs（mihomo -t 校验不过旧配置不动、原子 rename、.bak 回滚、指纹缓存；所有 PUT /configs 只在 reload_config_tx）；内核常驻（启动即起、关代理/TUN/测速/被接管让出都不杀、reload_core 只热重载，普通内核开 TUN 才换 root 一次）；前端六页+ConfirmDialog 拆组件（模板逐字搬移）；ipc.rs（44 通道表、类型化参数、错误码 CONFLICT/PORT_CONFLICT/NO_SUBSCRIPTION/PRIVILEGE_REQUIRED/CORE_NOT_READY/INVALID_ARG 进 error.log）；docs/真机点测清单.md。
- 顺带修：start_core 循环变量 `_` 被引用（all-targets 编译错误，旧代码从未真编译过这一行）。
- 验证：单测 29/29，cargo check --target aarch64-apple-darwin --all-targets 零警告（fake-cc+占位内核文件，验后已删），vite build + render PASS。未真机验证：打包后按点测清单逐项点（常驻内存、关代理不断网、TUN 开关零密码、坏配置回滚）。

## 2026-12-21 规则页增删未接线
- 后端 add-rule/delete-rule/restore-rules 与界面函数都在，规则页模板没挂输入框/按钮，真机无入口。已接线并同步，热更新生效，真机待点。

## 2026-12-22 TUN接管验证地址写死198.18.0.1（V2应为198.19.0.1）
- 根因：mihomo TUN 网卡地址跟 dns.fake-ip-range 走，V2 fake-ip 段是 198.19.0.1/16（与 V1/Clash Verge 的 198.18 段隔离），utun inet 是 198.19.0.1；verify_tun_takeover 却写死找 inet 198.18.0.1，TUN 真接管了也永远验不过、误报未接管并回滚。
- 修复：验证地址改 198.19.0.1（注释/错误日志同步），单测回归锁 inet 198.19.0.1 + 禁止 inet 198.18.0.1 + fake-ip-range 一致性；点测清单同步。Rust 改动需打包真机复测。

## 2026-12-22 接管后全机没网
真机：当前节点测速 336ms 但 dial PROXY 全超时（ip-api/ipinfo/ipify），接管系统代理后 CV 断开、V2 没网、Muse 断连。根因：接管前不验节点真通，测速用 http generate_204 被劫持假活，自动切换又被「测速还活」否决。修复：https 测速、接管前验证/换活节点/无活节点不接管保留原设置、dial 超时强制换其它节点。单测 30/30，未真机验证，需打包。

## 2026-12-22 TUN 19091 残留冲突
- 只报19091、lsof无监听：控制口TIME_WAIT使bind误判占用。port_free改连接探测；reclaim三轮TERM/KILL+助手stop；ensure_core冲突2秒重试。

## 2026-12-22 CV TUN逐行对照：普通内核换root是残留冲突源头
- CV源码：feat/proxy.rs toggle_tun_mode只patch enable_tun_mode；feat/effects.rs Tun=>ClashConfig（macOS不RestartCore）；feat/executor.rs ClashConfig=>update_config_in_patch事务热重载；core/manager/lifecycle.rs startup_decision Service Ready恒Service（与TUN无关），start_core_inner已运行即no-op，stop只在退出/重启/换核且先清系统代理，sidecar停等exit回执5秒，控制口走unix socket不占TCP。
- V2偏差：助手已装但TUN关时仍起普通内核，开TUN stop_core换root、关TUN又...每次启停撞45617/19091残留（19091 TIME_WAIT误判已由并行修复改连接探测）。
- 修复：use_elevated=tun||tun_helper_ready()，助手已装恒root常驻、TUN只热重载；助手未装且TUN关不弹密码起普通内核。认领残留root内核后reload_config_tx同步配置。助手脚本v2：scan_pids认领/stop pidfile丢失的本应用mihomo残留（新装生效，已装v1靠恒root常驻不再产生换核残留，不强制重装弹密码）。
- 验证：助手脚本sh -n+status+bad bin拒绝实测，单测见README。未真机验证，需打包。

## 2026-12-22 首页代理 IP 不显示（一直空白）
- 真机日志：11:46–11:54 多次查代理 IP 失败 HTTP 502，三站 dial PROXY 全 context deadline exceeded（当前节点假活）；11:54:33 自动切换到美国硅谷8 后 11:54:42 查到 IP 并显示。
- 根因：查询失败前端静默吞掉、IP 卡空白无原因、无自动重试，只能等节点切换/手动刷新；且系统代理/TUN 关时 loadIpInfo 直接返回不查，与内核常驻 + ip-check 专用入口强制走 PROXY 的新架构矛盾，手动刷新还误报「内核未运行」。
- 修复：内核常驻即可查（不看系统代理/TUN 开关）；失败原因红字显示在 IP 卡（不弹框、保留上次结果）；无结果时 15 秒后自动重试（refresh 周期检查，节点自动切换/内核恢复后自动补查）。单测 31/31，vite build PASS，界面热更新同步桌面。

- 2026-12-22 TUN 关自动恢复/打开系统代理与内核随订阅启停是耦合错误：CV 两开关各 patch 一字段（Tun=>ClashConfig 热重载、SystemProxy 独立 Effect），内核 setup 起、quit 停。已删 restore_proxy 与 TUN 通道内 set_system_proxy，should_resident 只看 quitting，无订阅空配置常驻，删光订阅不杀内核。未真机验证，需打包。

## 2026-12-22 每次打包启动弹访问桌面权限
- 根因：热更新 hot_dist_dir 指向 ~/Desktop/VueClashMimoV2/renderer-dist，每次启动读桌面；桌面是 macOS TCC 保护目录，未签名/adhoc 签名每次打包 App 身份都变，TCC 当新 App 重新弹框。加 NSDesktopFolderUsageDescription 也没用，仍每次弹。
- 修复：hot_dist_dir 改数据目录 ~/Library/Application Support/VueClashMimoV2/renderer-dist（不在 TCC 保护范围），代码内零 Desktop 路径；以后界面热更新同步到数据目录（assets 先、index.html 最后），桌面源码只放源码。单测 34/34 回归锁禁止 join("Desktop")。Rust 改动需打包一次，之后启动不再弹桌面权限；未真机验证。

## 2026-12-22 首页当前节点/代理IP右侧空白浪费
- 右列 1.75fr（980窗约502px）但内容短左对齐，右半边空白。改 1.18fr/1.32fr，右列约409px，宽度匀给左列；自动选择下拉 min-width 420→380px 不超卡宽。界面热更新。

## 2026-12-22 打开软件查IP报「内核未运行」假失败
- 真机 12:02:24 新包启动加载数据目录界面，12:02:25 界面查 IP 报内核未运行，12:02:25.7 轮询才拉内核，12:02:31 内核起来。根因：proxy_info 见内核没跑直接报错，不等 setup/轮询的 ensure_core，启动竞态必现。
- 修复：proxy_info 内核没跑时先 ensure_core（启动互斥防并发），成功继续查 IP，失败报「内核未运行且自动拉起失败：真实原因」。单测 36/36。Rust 改动需打包，未真机验证。

## 2026-12-22 六页界面太大系统性紧凑
- 用户：首页/节点/订阅/规则/日志/设置 6 页都太大。根因：2026-12-21「全字体放大」一档（正文15/页头58/菜单16/44/节点卡56/规则行44）叠在 980×660 窗口上，节点页滚动高 853、设置页 980 窗还差 4px 一屏、880 最小窗首页滚动高 974 且品牌名溢出侧栏 3px。
- 修复：App.vue 末尾追加紧凑覆盖块（不改历史块）：正文14/1.4、页头46/标题18、页面边距6/8、菜单15/38、开关42×25、按钮5/12、输入/搜索行32高、首页卡8/11+gap8、自动选择38高、节点卡48高、订阅导入32高/流量图52高/订阅卡标题16.5、规则行36、日志12.5/1.55、设置行4/7；日志/规则列表 max-height 改 calc(100vh-205/190px) 用满窗口；880 品牌12px/图标26px。模板内联 margin 同步收（节点协议卡 8→6、规则/日志 kv 4/10→3/8）。结构/颜色/延迟浅色/1.18+1.32 列宽/IP 与内核同行对齐不变，未改 Rust。
- 验证：单测新增紧凑回归锁（全套见 README 当日条目）、vite build、官方 render PASS；Electron 假桥 mock 数据截图 980×660+880×600 六页：980 节点页滚动高 853→704、设置/订阅/规则/日志一屏放下，880 首页 974→831、节点 1045→704、设置 1179→988；两尺寸无横向溢出，980 首页 IP/内核顶底同线（384/654），品牌右边距 980:32px/880:28px。未真机验证：Mac 字体比 VM 宽，热更新后需真机看六页是否合眼、880 品牌是否贴边。

## 2026-12-22 12:02 真机四项全失败（系统代理/TUN/内核/查IP）逐项根因
- 真机日志时间线（CST）：12:02:24 新包启动、12:02:31 root 内核常驻 pid=66799 起；
  12:02:48 起查 IP 三站 dial PROXY 全 context deadline exceeded→502；
  12:04:08-52 点 TUN 五次，每次 5.4 秒判「未接管」回滚；
  12:04:39/43/54 接管前验证报当前节点美国硅谷 https 测速 167-200ms「真通」；
  12:04:41 看门狗「系统代理被关闭，自动恢复为 127.0.0.1:45617」；12:06:32 内核关。
- TUN 根因（验证假阴性）：TUN 其实已接管——core.log 有 198.19.0.1 源地址流量进内核
  （match Match/DomainSuffix）。macOS mihomo auto-route 不改 default 路由，
  加分流路由 0.0.0.0/1+128.0.0.0/1 走 utun（netstat 显示 0/1、128.0/1）；
  verify_tun_takeover 只认 route get default 走 utun，永远验不过、每次回滚。
  修复：tun_takeover_iface 纯函数认 default 走 utun 或两条 /1 分流都走该 utun，
  失败日志带路由证据；Rust 单测+独立 rustc 实测分流格式。
- 查IP/系统代理根因（死节点假活+换节点不落盘+root 日志盲区）：当前节点美国硅谷
  gstatic 测速活、真实 dial 全超时。11:54 自动切换到美国硅谷8 后查 IP 成功，
  但切换只改内核 API 选择没落盘 state，11:59/12:02 重启 apply_selection 选回死节点；
  且 root 内核日志由助手直写 core.log 不过 push_log，maybe_switch_on_timeout
  对 root 内核是死代码，几十条 dial 超时一次没换。修复三处：自动切换落盘
  selectedGroup/selectedNode；polling 尾随 core.log 新增 mihomo 行查 dial 超时；
  proxy_info 查 IP 失败直接触发换节点（30 秒冷却）。接管前验证改真流量查出口 IP
  （ip-check 入口强制 PROXY），不通换候选并复核、最多 3 个，不再只看测速。
- 系统代理根因（看门狗抢回）：CV enable_proxy_guard 默认关；V2 看门狗却在系统代理
  被外部关闭后 5 秒自动恢复，和用户/Clash Verge 打架。修复：被外部关闭或被接管都
  同步意愿为关、不抢回、清终端注入，内核常驻不杀。
- 内核：本轮内核其实一直活着（pid=66799、控制口/查IP入口都响应，502 是节点 dial
  超时不是内核死）；但 core_running 对 root 内核只看 pid 记录，进程真死了会假报
  运行中且轮询不自愈。修复：kill -0 探活（Operation not permitted 算活），
  死了清 pid/elevated 让轮询拉起。
- 验证：npm test 38/38；cargo check --target aarch64-apple-darwin --all-targets
  exit=0 零警告（假 cc+占位内核，查完已删）；TUN 解析独立 rustc 断言过。
  Rust 改动需打包真机复测：开系统代理应真查 IP 换到活节点、TUN 开日志出现
  「分流路由走 utunX」、关系统代理不被抢回、查 IP 不再连环 502。

## 2026-12-22 热更新改数据目录后仍弹访问桌面：CARGO_MANIFEST_DIR 烘焙桌面路径
- 现象：12:02 新包（热更新已读数据目录）启动仍弹「访问桌面文件夹」，用户 12:14 追问。
- 根因：core_bin() 与 write_config() 的 geo 候选无条件先拼 env!("CARGO_MANIFEST_DIR")/../core 并 exists() 探测。CARGO_MANIFEST_DIR 是编译机源码绝对路径，用户机打包=~/Desktop/VueClashMimoV2/src-tauri，探的就是桌面源码 core/；桌面 TCC 保护+adhoc 签名每次打包身份变，每次启动必弹。且探测命中时用桌面源码内核、不用包内 resource 内核。
- 全查：src/src-tauri/tauri.conf/capabilities/vite/index/scripts 内 Desktop/Downloads/Documents/home_dir 引用，除注释与 speed-test 的 ubuntu-desktop ISO URL 外，运行时路径只有这两处 CARGO_MANIFEST_DIR；其余全在 Application Support/VueClashMimoV2、LaunchAgents、.zshrc/.bashrc。
- 修复：dev_core_dir() #[cfg(debug_assertions)] 才返回 manifest 路径，release 恒 None；core_bin 只认包内 resource_dir，兜底数据目录 mihomo/（不存在如实报错，绝不回桌面）；geo 候选同样门控。
- 验证：单测 38/38（新增 CARGO_MANIFEST_DIR 只许 debug 门控、core_bin 内零引用回归锁）；cargo check aarch64 见同步报告。未真机验证，Rust 需打包后启动确认不弹。

## 2026-12-22 TUN 确认弹框删除
- 用户要求 TUN 不要弹框。toggleTun 删除 askConfirm 分支，点开关直接 call tun 通道；失败仍 toggleError 红字+error.log。系统代理接管确认（CONFLICT）保留应用内弹框。单测新增 toggleTun 内禁止 askConfirm 回归锁。界面热更新同步数据目录+桌面源码。

## 2026-12-22 TUN 验证多条分流路由误杀（error.log 12:14 最新错误）
- 现象：error.log 最新一条 12:14:19「TUN 未验证到接管…路由证据：default 192.168.5.1 en1 | 1 198.19.0.1 utun7 | 2/7 … utun7 | 4/6 … | 8/5 … | 16/4 …」，TUN 开 5 秒被回滚；core.log 同期有 198.19.0.1 源流量进内核，证明已接管。
- 根因：tun 配置 route-exclude-address=["127.0.0.0/8"]，mihomo auto-route 排除该段后把分流路由拆成 1(/8)、2/7、4/6、8/5、16/4、32/3、64/2、128.0/1 共 8 条；验证只认 0/1+128.0/1 两条，永远差一条 0/1。上一轮修 default→两条 /1 时没拿真机 netstat 全表核对拆法。
- 修复：tun_takeover_iface 按覆盖面判定——走该 utun 路由按前缀算覆盖地址数（同 dest 去重、前缀>16 不计），>=90% 判接管（真机 99.6%、两条 /1 为 100%、单条 /1 为 50% 不算）；verify 改查 route -n get 8.8.8.8 界面（只查表不发包），证据留 12 行。Rust 单测加真机 netstat 原文用例。
- 同期日志核对：12:13:58 查 IP 502→触发自动换节点→12:14:01 切美国硅谷8→12:14:26 起接管前真流量验证查到出口 IP→12:14:50 代理 IP 三站一致显示。查 IP/系统代理/内核常驻这轮已通，剩下只有 TUN 验证误杀。
- 验证：单测 38/38；cargo check --target aarch64-apple-darwin --all-targets 通过（fake-cc+占位内核，验后已删）。未真机验证，Rust 需打包后开 TUN 看日志「TUN 已接管数据包」。

## 2026-12-22 全量代码扫描修复（#bug #崩溃 #并发 #错误提示 #优化）

- `set_terminal_env`：`.zshrc/.bashrc` 被手工改坏（END 标记在 START 之前）时 `replace_range(a..end)` 会 panic 崩主进程；改为从 MARK 之后找 MARK_END，保证 end > a。
- `load_state_recover`：state.json 半截/损坏（非对象 JSON）时此前静默用默认配置覆盖写回，丢用户订阅与设置；改为先备份 `state.json.corrupt-<pid>` 并写入 recovered 提示，再以默认值启动。
- `config_tx`：`tmp_path` 由固定 pid 改为 pid+原子序号，消除 bridge 并发/后台线程同时 `write_config` 共用临时文件的竞态；`rollback` 改临时文件+rename 原子还原。
- `trigger_node_switch`：线程内用 Drop 守卫复位 `node_switching`，线程 panic 也不会永久卡死自动切节点。
- 热更新静态服务器：先做路径词法检查，再 `canonicalize` 校验真实路径必须位于 dist 目录内（防符号链接越界读 `state.json` 等文件），单文件上限 64MB；`hot_resolve` 对根路径/以 `/` 结尾路径即使目录暂不存在也落到 `index.html`（修复 `hot_resolve_path` 单测在 /tmp/dist 不存在时失败）。
- `open_path`：子进程后台 `wait()` 回收，消除每次打开目录/日志留下的僵尸进程；spawn 失败静默不 panic。
- 其他：`update-check` 网络失败/非 JSON/空数据友好中文提示。
- 验证：`cargo test` 14/14、`npm test` 38/38、`vite build` 通过；Rust 改动需重新打包生效。

## 2026-12-22 TUN/系统代理/内核/退出全链路修复（#bug #TUN #系统代理 #内核 #退出 #真机点测）

- 用户反馈：TUN 打开弹框、TUN 开/关都失败；TUN 失败连带系统代理无法开关/无法上网；内核总启动失败；要求打开 App 就启动内核、退出 App 结束、启动别弹桌面权限框。按要求先扫 error.log/core.log 再修。
- 日志定位（12:14 旧包）：TUN「未验证到接管…路由证据」因多条分流路由被误杀（前轮已改覆盖 ≥90% 判定）；系统代理指向已退出 Clash Verge 的失效 127.0.0.1:7897 被当冲突，且关闭时还原旧快照导致整机断网；启动弹 TCC 因 release 仍探测 CARGO_MANIFEST_DIR/桌面路径（前轮已改为数据目录）；内核启动失败后确认 root 内核可常驻，问题在关 TUN/失败路径会 stop_core。
- TUN（app.rs dispatch "tun"）：删除 prev_snapshot/restore_snapshot；对标 Clash Verge 只 patch enable_tun_mode 热重载。打开：内核未起走 ensure_core（内含接管验证），已起则 reload_config_tx + verify_tun_takeover；关闭：先 monitor_tun_learn(flush=true) 学最后一波，reload 后轮询 20×150ms 确认 utun/分流路由撤掉才算成功。任何失败只回滚 TUN 开关（开失败确保关、关失败恢复开）并返回错误，内核常驻不杀、系统代理不动；start_core_inner 接管验证失败也只回滚 tun 配置不再 stop_core；ensure_core 遇「未接管/TUN 特权助手」不重试（避免被“内核已在运行”当成功）。TUN 全程无确认框（前端 toggleTun 直调 tun 通道）。
- 系统代理（detect_conflict/stop_system_proxy_only/start_all）：新增 local_endpoint_alive（本机 host 250ms TCP 探测是否真在监听，非本机按活着算），失效的本机端口不算冲突，V2 直接接管；删除接管前快照与还原逻辑，关闭只关闭指向本软件的代理，不再还原别的软件留下的 7897 死快照；start_all/stop 清 proxy_cache 强制重读系统代理状态；确认弹框文案改为「只关闭指向本软件的代理，不还原旧设置」。
- 退出/内核：cleanup 等待 4s→8s（先关系统代理再停内核，防 networksetup 串行调用耗尽时间留下孤儿 root 内核）；新增 libc 依赖与 SIGTERM/SIGINT/SIGHUP 兜底（信号处理器只置 AtomicBool，后台线程调 cleanup 后 exit），kill/系统关机也能清理系统代理与停内核。
- 真机点测（新包 12-23 00:25 打包、桌面 .app，App pid 45677 / root 内核 45752）：启动即 `内核已以管理员权限常驻启动 pid=45752` + `内核已启动（内核常驻，系统代理未开、TUN未开）`，无桌面权限弹框（截图核对）；点系统代理接管 45617，networksetup web/secure/socks 三项均指 127.0.0.1:45617，curl 经 45617→204、直连百度 200、apple 200；系统代理开着点 TUN 开：无弹框，日志「TUN 已接管数据包：虚拟网卡 utun7 已创建，分流路由走 utun7（热重载，内核未重启）」，ifconfig 有 inet 198.19.0.1、netstat 多条 198.19.0.1→utun7 分流路由，联网正常；点 TUN 关：日志「TUN 已关闭（热重载，内核常驻未杀，系统代理继续可用…）」，utun/分流路由 0 条、内核仍在、系统代理开关未动；代理向外部关闭时看门狗记「系统代理已被外部关闭，V2 同步为关闭、不抢回（内核常驻不杀）」；SIGTERM 45677：日志「收到退出信号（SIGTERM/SIGINT），退出前清理：关系统代理、停内核」→ mihomo shutting down，App/mihomo 进程消失、utun 0 条、系统代理三项 Enabled:No。
- 验证：`npm test` 41/41（新增 TUN 失败隔离/失效端口不冲突/不还原快照/关闭确认路由撤/SIGTERM 兜底回归锁）；`cargo test --offline` 15/15（新增 dead_local_proxy_not_conflict）；`npx tauri build --bundles app` 成功（跳过 DMG 打包失败步骤）；renderer-dist 已同步、桌面 .app 已替换。
- 备注：点测期间本机 Clash Verge 在运行并占用 7897（活端口），且检测到另有并发操作在切同一 App 开关，冲突弹框分支本轮未稳定复现（12:30 旧包真机验证过弹框与确定接管），以单测+代码路径核对为准。

## 2026-12-23 全量扫描修复落地 + 系统代理/TUN 真机功能复核（#bug #性能 #安全 #TUN #系统代理 #内核 #真机点测）

- 扫描报告：docs/全量代码扫描与架构分析.md（技术栈 Tauri2+Rust+Vue3+Vite6+mihomo、双入口网络原理、44 IPC 通道、内存实测 App 主进程 48.1MB）。本轮按“先保证系统代理/TUN 正常使用”修复：
- state.json 原子写：写 `state.json.tmp-<pid>-<seq>` + `sync_all()` + rename，损坏文件读取后保留 .bak 备份恢复；不再直接覆盖半截写。
- 订阅脏规则：`subscription_rules` 缺策略段的规则（如 `DOMAIN,x`、`DOMAIN,c,no-resolve`）直接跳过，不再补成 `DOMAIN,PROXY` 让 `mihomo -t` 整份失败；逻辑规则（AND/OR/NOT）按括号深度 `split_top_level` 拆分，不被内部逗号拆坏。
- sidecar 日志管道：空行不再 `break` 退出读取线程（否则约 64KB 日志塞满管道卡死内核），只有读错误/EOF 才退出。
- 内核自动拉起退避：新增 restart_fails/restart_next_at，瞬时失败 2→4→8…上限 60s，永久失败（授权取消/找不到内核/端口冲突/配置校验/助手不可用/未接管）5 分钟后再试，避免每秒 build_config+写配置+校验+sudo 风暴。
- 关闭系统代理只关“指向本软件端口的 (服务,协议)”（不再一票关掉所有服务），并绕过缓存回读；不还原旧快照。
- cleanup 并行：关系统代理与停内核并行（各 8 秒预算内）避免 networksetup 串行超时留孤儿 root 内核；SIGTERM/SIGINT/SIGHUP 兜底验证通过（kill -TERM 后 App/mihomo 均消失）。
- V1 种子订阅竞态：下载完成后若内核已运行立即 reload_core 热重载，节点页不再一直空等到手动操作。
- 内核配置保存保护：external-controller*/external-ui*/listeners 由应用统一管理，改值拒绝保存；tun.enable 必须走首页 TUN 开关（带接管验证/回滚）。
- 热更新服务器：并发连接上限 16、单行 2KB、请求头合计 8KB、读写各 5 秒超时、线程栈 128KB；单实例握手改随机 nonce（`ClashMimoV2 focus <hex>` 必须原样回显）。
- 终端环境变量 rc：不存在且关闭时跳过、循环清全部标记、改前备份 .vueclashmimo.bak 原子写，修复标记倒置时 replace_range panic。
- core_running 改用 `libc::kill(pid,0)`（EPERM 视为存活），去掉每秒多次 fork `/bin/kill`。
- 前端业务错误捕获：ctxEditProfile/ctxCopyUrl/openKernelConfig/openEditor/saveEditor/saveDns 等补 try/catch，失败只回传 error.log 不弹全局错误框。
- 最小窗首页排版：880×600 仍两列（左列系统代理/TUN+代理模式+内核，右列当前节点+代理IP），卡片自适应高度、整体可滚动；桌面 961+ 不变。
- TUN 特权助手：新装写 v3 硬化解（只跑 root 属主内核副本、sudoers 仅免密 start/stop/status、配置按 SUDO_USER 推导并校验属主）；**老机器已装 v1/v2 继续沿用原 start bin dir log 参数免密**，不强制升级弹管理员密码框。实测本机 12-21 装的 v1 助手：TUN 开/关全程无弹框。
- 真机点测（12-24 00:12 新包，App 50134 / root 内核 50197）：启动即「内核已以管理员权限常驻启动」「内核已启动（系统代理未开、TUN未开）」；点系统代理弹冲突确认框（7897 Clash Verge 活端口）→ 点确定接管，Wi-Fi 三项均指向 127.0.0.1:45617，curl 经 45617→204、直连百度 200；点 TUN 开无弹框，日志「TUN 已接管数据包：虚拟网卡 utun7 已创建，分流路由走 utun7（热重载，内核未重启）」，ifconfig 见 198.19.0.1、netstat 14 条 utun 路由；点 TUN 关日志「TUN 已关闭（热重载，内核常驻未杀…）」，utun/路由清零、内核 pid 不变、经 45617 仍 200/204；再点系统代理关，UI 变 off、核心保持运行、直连正常（OS 随后被外部 Clash Verge 重新设回 7897 是其自身行为，非本应用还原）；SIGTERM 退出清理日志与进程消失验证通过。
- 测试：`npm test` 42/42（新增助手版本兼容断言）、`cargo test --offline` 17/17（新增订阅脏规则/热更新限行单测）、`npx tauri build --bundles app` 成功；renderer-dist 已同步，桌面 .app 已替换。

## 2026-12-24 核心三件事独立 + 多网卡主用服务判定（#系统代理 #TUN #内核 #看门狗 #热重载 #查IP #真机点测）

- 内核生命周期：只跟 App 启动/退出绑定（有订阅启动即 root 常驻、Cmd+Q/SIGTERM 退出清理停内核）。修复启动/退出竞态：`start_core`/`claim_start`/`start_core_inner` 均检查 `quitting`，root 路径拿到 pid 后若正在退出立刻 `sudo -n helper stop`，普通路径立即 kill+wait，`start_core` 返回后若 quitting 再 `stop_core`，避免退出瞬间留下孤儿内核。
- 热重载保留所选节点：mihomo `PUT /configs?force=true` 热重载后 Selector 会回到配置里第一个成员。新增/重写 `apply_selection`：按 `state.selectedGroup/selectedNode` 先 `PUT /proxies/GLOBAL {"name":"PROXY"}`，校验成员存在（`member(&grp,&node)`）再 `PUT /proxies/PROXY`，Selector 分组再 `PUT /proxies/{grp}`；`reload_config_tx` 成功与回滚、`mode` 切换、TUN 热重载后都调用；`select-proxy` 把全球智能/香港智能/AI专用 分组内切节点也落盘 `selectedGroup/selectedNode`，解决“代理开着却悄悄走别的节点/热重载后无网/查 IP 与所选节点不一致”。
- 查 IP 与接管验证同路径：删除 `ip-check` 专用 listener 与 `ip_check_port`（`Shared`/`infra_config`/`build_config`/`start_core_inner` 全清），`proxy_info` 与 `verify_current_node_or_switch` 均改走系统代理同一 mixed 端口（`state_port(shared)`）：规则/全局=所选节点出口，直连=本地出口，与系统代理实际流量完全一致。
- 系统代理打开不再弹冲突确认框：`start_all` 删除 `CONFLICT:` 拦截/`force`/让出逻辑，检测到其他代理软件（如 Clash Verge 7897）只记日志“系统代理原指向其他代理软件（…），本软件直接接管为 127.0.0.1:…（端口互不冲突，不依赖/不影响其他软件）”后直接接管；前端删除 `ConfirmDialog` 引用/`confirmBox`/`askConfirm`/`toggle-force`，`toggle()` 直接调用；`dispatch` 日志过滤去掉 `CONFLICT:` 豁免。关闭只关指向本软件端口的 (服务,协议)，不还原旧快照。
- **多网卡主用服务判定（12-24 02:18 真机根因）**：本机有 3 个网络服务（10G网线 en0 / Thunderbolt Bridge bridge0 / Wi-Fi en1）。Clash Verge guard 只改写主用服务 Wi-Fi 的代理为 7897，而 10G/Thunderbolt 仍指向 45617；旧判定“任一服务指向本软件就算开着”被非主用服务骗过 → 看门狗永不重新接管、界面显示已连接，实际流量走 7897/被关闭，查 IP 与系统代理出口不一致。新增：
  - `active_service_name()`：`/sbin/route -n get default` 取默认出口网卡 → `networksetup -listnetworkserviceorder` 的 `Device:` 映射服务名；TUN/VPN 默认路由为 utun/lo 时退回按服务顺序找第一块 `ifconfig` up 且有 inet 的物理网卡；5 秒缓存。
  - `system_proxy_states_raw` 每个服务带 `active` 字段；`ProxyOwner{Ours,Off,Other(desc)}` + `proxy_owner/proxy_is_ours`：主用服务启用的协议全部指向本软件才算 Ours；指向别的端口（7897 等，不论对方是否存活）是 Other 不是 Off；主用服务一个代理都没开是 Off；无主用信息时退化为任一服务判定。
  - `state` 接口 `systemProxyOn`、启动恢复 `ours`、关闭/回滚判定统一按主用服务（`proxy_is_ours`；关闭/回滚仍用 `states_any_ours` 把所有指向本软件的残留关干净）。
- 看门狗重写：5 秒全量扫描 → 2 秒一轮、`active_proxy_state_raw()` 只读主用服务 3 个代理（约 50ms）；`desired_proxy=true` 期间主用服务被其他软件改走或被关闭/清空，一律 `set_system_proxy(true)` 重新接管回本软件端口（不弹框、不让出、不改/不停对方软件与内核；日志 30 秒节流）；流量整点结算仍 5 秒一次。模拟改 Wi-Fi 为 7897 后 0.73 秒恢复 45617；Verge guard 运行期间约 60 秒改写一次、V2 2 秒内恢复。
- `set_system_proxy` 优化：开启只写“和本软件端口不一致”的 (服务,协议)（旧实现每次全服务 21 次 networksetup 重写，真机重接管耗时十几秒、给对方 guard 大窗口），写完 `system_proxy_states_fresh` 回读，若被插队改走立刻补写，最多 4 轮仍不对才报错；关闭后回读确认无指向本软件的残留（被改回/权限不足报错）。
- 测试：`npm test` 44/44（改写测试 12 旧“同步为关闭、不抢回”断言；新增测试 44 锁主用服务判定/看门狗 2 秒重读/差异写回读补写）；`cargo test` 17/17；`npx tauri build --bundles app` 成功（81.68 MiB，二进制 md5 `0d6f9890381e8687bb5ff50b02c69228`）。
- 真机点测（12-24 02:34 新包，App pid 87168 / root 内核 87223，期间 Clash Verge 运行占 7897）：
  - 启动：`内核已以管理员权限常驻启动 pid=87223`、`内核已启动（内核常驻，系统代理未开、TUN未开）`，无弹框。
  - 点系统代理（Wi-Fi 正指向 7897）：无确认框，日志直接接管 45617 + 接管前验证出口 IP `142.0.138.58`（[Ghepler] 美国硅谷6）；三服务均 45617，scutil 45617，google 204 / baidu 200，`proxy-info` 142.0.138.58 与所选节点一致。
  - 看门狗：手工把 Wi-Fi 改 7897（10G/Thunderbolt 仍 45617），0.73 秒内被拉回 45617，日志“系统代理被外部改走（127.0.0.1:7897（Web）），已按开关状态重新接管回 127.0.0.1:45617”；Verge guard 周期改写时同样 2 秒内恢复。
  - 三模式：规则=142.0.138.58（美国硅谷6）、全局=142.0.138.58、直连=113.201.51.116（本地联通），`proxy-info` 与系统代理出口一致，内核 pid 全程不变。
  - TUN：系统代理开/关两种状态下点 TUN 开/关均无弹框；开=utun7+分流路由走 utun7、热重载内核未重启、TUN 数据出口 142.0.138.58、系统代理状态不变；关=utun7 撤销、系统代理仍开且经 45617 google 204/baidu 200；内核 pid 81149 全程未变（实测轮次）。
  - 关系统代理：仅关闭指向 45617 的协议（三服务），内核常驻不杀，直连百度 200；Wi-Fi 随后被 Verge guard 写回 7897 属对方行为与本软件无关。
  - SIGTERM：1 秒内 App 与内核退出，日志“收到退出信号（SIGTERM/SIGINT）…”，V2 无代理残留。
  - 探针注入已清理：数据目录 `renderer-dist/` 为干净构建（无 probe.js）。
- 备注：02:27 桌面 `VueClashMimoV2.app` 被外部移走（Desktop 目录 mtime 02:27:16）导致进程被结束，系统代理残留死端口 45617；重新部署后启动即识别主用服务指向本软件并拉起内核恢复。App 被强杀/崩溃不会走 cleanup，会残留 OS 代理，下次启动自愈；正常退出（Cmd+Q/SIGTERM）清理干净。

## 2026-12-24 V2 与 Clash Verge 互斥（#互斥 #系统代理 #TUN #看门狗 #真机点测）

- 背景：上一版看门狗每 2 秒把系统代理重新接管回 45617，Clash Verge 的 guard 又改回 7897，两边同时显示已打开、来回抢，流量走错导致 V2 无法上网，也干扰正在用的 Clash Verge。新口径：V2 与 Clash Verge 必须互斥，不能同时打开，不互相抢写。
- 互斥判定（`app.rs`）：`other_live_proxies`（主用服务启用的协议指向其他“活着”的本机端口，250ms TCP 探活；死端口不算占用）、`foreign_tun_takeover`（存在非 198.19.0.1 的 utun 且默认/分流路由覆盖 >=90% IPv4 即外部 TUN 接管）、`foreign_occupancy`（以上任一命中）。
- 打开入口拒绝：`start_all` 与 `"tun"` 开启分支在改任何状态前调用 `foreign_occupancy`，命中即返回业务错误并写 warning 日志，不弹确认框、不写 OS 代理、不热重载、不杀内核；关 TUN 始终允许（让出）。`"tun"` 分支加 `proxy_busy_guard` 防看门狗半途误判。
- 看门狗重写为 5 秒被动同步（不再抢）：读取主用服务归属 + 外部活端口 + 外部 TUN；有其他软件占用时立即让出——只关指向本软件的 (服务,协议)、TUN 同步置 false 并热重载、desired_proxy=false、we_set_proxy=false，日志“检测到其他代理软件占用（…），本软件互斥让出…”；无占用但系统代理被外部关闭或只剩失效死端口则同步关闭、不抢回。
- `state` 接口新增 `systemProxyOwner`（ours/off/other）与 `systemProxyOther`；前端 `App.vue` 存 `proxyOther`，首页在未连接时显示“系统代理正由其他代理软件占用（…）· 本软件与它互斥未抢占，要用本软件请先关闭对方”；`toggle` 失败后缀改为“系统代理未指向本软件、网络不受影响”。
- 清理：移除 `Shared.proxy_reassert_at`；`start_all` 不再走 `detect_conflict` 直接接管日志。
- 测试：`npm test` 44/44（更新旧接管断言并加互斥断言）；`cargo test` 18/18（新增 `mutual_exclusion_helpers` 覆盖外部 TUN/活端口/死端口/本软件自身）；`npx tauri build --bundles app` 成功（81.68 MiB，md5 `4cf8d8bd636cfd770e069755c833004e`）。
- 真机点测（12-24 02:43 新包，App pid 94075 / root 内核 pid 94135；Clash Verge 运行占 7897）：
  - Verge 占用时：点系统代理/TUN 均无弹框、直接拒绝并在开关下方红字显示互斥原因；OS 代理保持 Wi-Fi=7897、10G/Thunderbolt off，内核 pid 不变；界面从启动即显示“未连接”及“正由其他代理软件占用…未抢占”。
  - 临时结束 Verge 界面进程（内核仍监听 7897）并关闭 OS 代理状态后点系统代理：成功打开，三服务均 45617，google 204 / baidu 200，出口 IP `142.0.138.58` 与所选节点 [Ghepler] 美国硅谷6 一致，`proxy-info` 一致，内核 pid 不变；此时 TUN 开/关回归通过（utun7 创建/撤销、系统代理保持 on、google 204、内核 pid 不变）。
  - 重开 Clash Verge：Verge 将 Wi-Fi 改回 7897 后，V2 5 秒内让出并记录“检测到其他代理软件占用（系统代理 …7897…），本软件互斥让出…”，只关 10G/Thunderbolt 的 45617，desired_proxy=false、界面未连接并提示占用，内核常驻；持续观察无来回抢（OS 恒定 7897，Verge 经 7897 google 204）。
  - 探针注入已清理，数据目录 `renderer-dist` 为干净构建。

## 2026-12-25 代理互斥规范（#代理互斥 #ProxyLease #状态机 #只看主用服务 #外部释放不自动恢复 #TUN-IPv6 #配置事务并发 #诊断清理 #真机点测）

- 背景（用户纠偏）：上一版看门狗只做“被动同步让出”，但仍存在多处不符合互斥口径——`set_system_proxy` 关闭时会按 `mac_services()` 扫描全部服务、`active_proxy_state_raw` 走 5 秒缓存、旧版 10G/Thunderbolt 遗留 45617 会被日常开关顺手清理、外部代理释放后状态语义不清、TUN 检测只看 IPv4 覆盖。本次按“V2 只管理当前主用网络服务、外部代理优先、释放后必须手动恢复、绝不修改/终止 Clash Verge”重写。
- **明确废弃**：旧文档中“看门狗 2 秒重新接管回 45617”“看门狗按开关状态自动抢回”“关闭时清理所有服务旧配置”均为已废弃设计，自 2026-12-24 `3c14c8b` 起不再自动抢回，自本次 2026-12-25 起进一步禁止自动恢复并只操作租约服务。历史段落仅作变更记录，不代表当前行为。
- 状态机（`runstate.rs`）：新增 `ProxyState { Off, Starting, Active, Yielded, Failed }` 为单一事实源，移除 `RunState.desired_proxy` 布尔字段（改为由状态推导 `desired_proxy()`）；新增 `proxy_error`、`manual_required`、`active_service`、`proxy_external_released`、`generation`；唯一转换入口 `begin_proxy_start/mark_proxy_active/mark_proxy_yielded/mark_proxy_off/mark_proxy_failed/mark_external_released`；`snapshot()` 输出 `proxyState/proxyError/manualRequired/activeService/externalReleased/desiredProxy`；`mark_external_released` 只在 `Yielded` 时置提示标记，绝不改回 Active/Starting；新增单测 `proxy_state_machine_transitions`。
- ProxyLease（`app.rs`）：`Shared` 移除 `we_set_proxy`，新增 `proxy_lease: Option<ProxyLease>`，记录 V2 实际写入的 `service/host/port/generation/web/secure/socks`（仅记录当前仍指向本软件端口的协议）；`from_state/has/any`；`set_system_proxy(true)` 回读全部协议指向本软件并写租约后才返回成功；切换主用服务时先按旧租约安全释放旧服务；关闭只按租约 `(服务, 协议)` 且当前 `kind_ours` 才 `networksetup -set...proxystate off`，被 Clash Verge 改成 7897 的绝不触碰；`release_lease_entries/rollback_written_service` 同样只处理仍指向本软件的项并回读确认无残留。
- 只操作当前主用网络服务（P0）：`service_proxy_state_raw(svc)` 只读单个服务三协议；`active_proxy_state_fresh()` 实时探测默认路由对应服务，识别失败返回 `[]`（不回退扫描全部服务）；`active_service_name_fresh()` 实时刷新缓存；`set_system_proxy(true)` 强制实时识别主用服务，写前/写后各再确认一次，主用变化或识别失败立即停止并回滚本次写入；写入前若该服务已有外部活代理直接拒绝（`当前主用服务 {} 正被其他代理软件占用`）；不遍历 `mac_services()`。
- 冲突检测统一范围（P1）：`ProxyOwner` 增加 `Unknown`；`proxy_owner/other_live_proxies/active_proxy_state_raw/foreign_occupancy/detect_conflict` 统一只看当前主用服务；`detect_conflict` 与 `states_any_ours` 保留为诊断/兼容用途；`system_proxy_states_fresh` 提供强制刷新路径；普通 UI 查询 5 秒缓存，关键开关/让出操作全部走实时探测并刷新 `proxy_cache`。
- 普通开关只处理租约（P1）：`stop_system_proxy_only` 只释放租约服务，不清理其他网卡旧遗留、不还原旧快照；新增独立诊断通道 `proxy-leftovers`（只读扫描全部服务列出旧版残留）与 `cleanup-proxy-leftovers`（必须传入用户确认的 `services`，跳过当前租约/主用服务，只关仍指向本软件端口的协议）；两个通道已登记进 `ipc.rs` 白名单（修复首次真机报“未知接口”）；设置页新增“旧版代理残留诊断（只读扫描）→ 显示服务/协议 → 确认清理”入口。
- 看门狗（P1）：仍 5 秒一轮只读检测；检测到外部占用：若 `Active`/有租约/开了 TUN → 按租约释放本软件系统代理项、清终端环境、TUN 同步置 false 并热重载（不杀内核）、置 `Yielded` 并写 `manual_required`；已 `Yielded` 时只保持不重复清理；**外部代理释放后只置 `proxy_external_released` 并保持 `Yielded`，绝不自动调用开启逻辑**，只有用户手动点击触发 `start_all` 才从 `Yielded → Starting` 并重新做完整冲突检查；系统代理被外部直接关闭（非占用）时同步 `Off`、不抢回；全程不调用 `kill/pkill/killall`、不写 7897、不动 Clash Verge 配置/进程/端口。
- TUN 外部接管检测增强（P1）：`foreign_tun_takeover(ifconfig, netstat4, netstat6, route4_default, route6_default, vpn_connected, other_proxy_running)`：候选为 UP 且带非本软件 IPv4 或全局 IPv6 的 `utun`；判定接管 = IPv4/IPv6 默认路由走它、或 IPv4 分流覆盖 ≥90%、或 IPv6 有 `default/::/0/前缀≤48` 且接口有全局 IPv6；归属 = 198.18 fake-ip 或存在其他代理进程（`verge-mihomo/clash-verge/非 vueclashmimo 的 mihomo`）→ 外部；仅 `scutil --nc` 有 Connected 且无其他代理进程 → 视为系统 VPN 不算；归属未知但确实接管 → 保守按外部占用提示“未知 utun”。`foreign_tun_takeover_system()` 收集 ifconfig、inet/inet6 路由、route get IPv4/IPv6、`scutil --nc list`、`ps -axo command=`。TUN 入口先强制刷新主用服务、再做 `foreign_occupancy` 检查；关 TUN 永远允许。
- 网络切换/端口变化：`lease_from_current_active()` 启动恢复只按当前主用服务重建租约；端口/TUN 变化先按旧租约释放旧代理，`reload_core` 失败或 `reapply_system_proxy` 失败都会置 `Failed/Yielded` 并清终端环境，不留下“显示 Active 实际未接管”；`reapply_system_proxy` 遇到外部占用归 `Yielded`。
- 配置事务并发（审计项）：`config_tx.rs` 新增全局 `TX_LOCK/lock_tx() -> TxGuard`，`write_config()` 与 `reload_config_tx()` 全程持锁；`write_config_unlocked()` 的 `config_fingerprint` 只在 `commit_atomic` 成功后更新（避免校验通过但提交失败导致指纹与磁盘不一致）；新增并发单测 `tx_serialized_under_concurrency`（4 线程并发 commit 后配置与 .bak 均为完整版本）。
- 前端（`src/App.vue`/`HomePage.vue`/`SettingsPage.vue`）：只展示后端状态、不自判所有权；`doRefresh` 读取 `activeServiceNow/systemProxyOwner/runState.proxyState/proxyError/manualRequired/externalReleased`；首页展示“当前主用服务 / 系统代理归属 / V2 状态（已关闭/启动中/已接管/已让出/失败）”；外部释放显示“外部代理已释放，V2 未自动恢复，请手动点击开启。”；让出/失败显示原因；开关仍只调后端 `toggle/tun`。
- 测试与构建：`npm test` 44/44（重写旧“看门狗自动同步/全服务扫描”断言，新增 2026-12-25 规范覆盖 + IPv6/VPN/租约单测）；`cargo test` 21/21（更新 `mutual_exclusion_helpers` 为 7 参数并新增 IPv6-only、系统 VPN、VPN+其他代理、unknown utun、非主用服务忽略等场景；新增 `proxy_lease_tracks_only_our_protocols`、`tx_serialized_under_concurrency`、`proxy_state_machine_transitions`）；`cargo check` 0 warning；`npm run build` 通过；`npx tauri build --bundles app` 成功（81.73 MiB，可执行文件 md5 `7f23b07865a71dfa788934ca2135d619`，已部署 `~/Desktop/VueClashMimoV2.app`）。注：仓库既有代码未按 rustfmt 全量格式化（HEAD 即 8000+ 行 diff），本次未整文件重排以免制造无关大 diff。
- 真机点测（12-25 00:15–00:26，新包；Clash Verge 全程运行 pid 96241 / 内核 96248 占 7897 未被改动或终止，V2 启动前 Wi-Fi=7897、10G网线/Thunderbolt Bridge 遗留 45617 三项）：
  - 占用拒绝：启动后 `proxyState=yielded`、`systemProxyOwner=other`、`activeServiceNow=Wi-Fi`，首页提示“正由其他代理软件占用…未抢占”；点「系统代理」「TUN 模式」均无弹框、开关下方红字显示原因，Wi-Fi 保持 7897、10G/Thunderbolt 保持 45617；7 秒后仍 `yielded`、V2 内核常驻。
  - 外部释放不自动恢复：外部把 Wi-Fi 三协议关掉（模拟 Verge 释放）后，看门狗 ≤5 秒置 `externalReleased=true` 且保持 `yielded`、`systemProxyOwner=off`，首页出现“外部代理已释放，V2 未自动恢复，请手动点击开启。”；持续观察 ≥60 秒（含 Verge guard 随后自行写回 7897 的场景）均未自动打开；手动再点系统代理时若 7897 又被占用则重新检查并拒绝。
  - V2 打开（Wi-Fi 空闲窗口）：点系统代理成功，仅 Wi-Fi 三协议写为 45617（10G/Thunderbolt 未被日常开关修改，仍保持当时的关闭/旧值），`proxyState=active`、`systemProxyOwner=ours`、`activeService=Wi-Fi`，首页显示“系统代理归属：本软件 / V2 状态：已接管”；经 `127.0.0.1:45617` 访问 baidu=200、gstatic=204。
  - 被 Verge guard 覆盖后让出：Verge guard 将 Wi-Fi 改回 7897 后 ≤5 秒看门狗置 `yielded`、`systemProxyOwner=other`，不触碰 7897、10G/Thunderbolt 未被清理，V2 内核仍运行（pid 20437），Verge 内核 96248 存活且经 7897 访问 200；界面显示“已让出、请手动点击重新检查并开启”。
  - 手动关闭：重新在空闲窗口打开成功（Wi-Fi 45617）后点关闭，Wi-Fi 三协议全部关闭，其他服务保持不动；`proxyState=off`、`systemProxyOwner=off`，首页“V2 状态：已关闭”；V2 内核仍在运行（pid 34036），终端环境变量标记已清除。
  - 残留诊断/清理：`proxy-leftovers` 返回 `10G网线`、`Thunderbolt Bridge` 的 Web/HTTPS/SOCKS（`leaseService=null, port=45617`）；按确认调用 `cleanup-proxy-leftovers` 后两服务被清理、复查 `items=[]`，Wi-Fi（Verge 7897）未被触碰。
  - 收尾：V2 已 SIGTERM 退出且无 V2 内核残留；数据目录 `renderer-dist` 恢复干净构建（无 `probe.js`）；Wi-Fi 已还原为 Clash Verge 的 127.0.0.1:7897（scutil 7897、curl 200），10G/Thunderbolt 旧版 45617 残留已按诊断清理为关闭；Clash Verge 进程 pid 96241/96248 全程未变。
- 已知限制/未真机覆盖：主用服务识别失败、操作期间默认路由切换回滚、IPv6-only/TUN/VPN 归属判定由 Rust 单测覆盖，未在本机伪造网络切换实测；本轮未做真实 TUN 开/关回归（TUN 入口占用拒绝已验证）；Clash Verge 自带 guard 会在数秒到数十秒内把系统代理写回 7897，因此 V2 真机成功打开需在对方 guard 尚未写回的空闲窗口进行，日常使用应保持两者只开其一。

## 2026-12-25 看门狗严格只读：不再定时写 Wi-Fi 系统代理配置（#看门狗只读 #不写WiFi代理 #不抢ClashVerge #热更新）

- 用户口径（最高优先级）：Clash Verge 已开启代理、监听端口并使用配置时，看门狗不得定时写 Wi-Fi 代理配置、不得抢；系统代理/TUN/内核/端口都不与 Clash Verge 争 Wi-Fi 代理配置。
- 修改 `src-tauri/src/app.rs` 的 `watchdog_loop`：
  - 删除“检测到外部占用时按租约调用 `set_system_proxy(false)` 释放本软件项”的全部写操作；看门狗函数内不再出现 `set_system_proxy` 调用、不再直接执行 `networksetup`（测试断言锁死）。
  - 外部占用时只更新状态机为 `Yielded`、清终端环境变量、同步关闭本软件 TUN（仅改 V2 自己的配置并热重载，不杀内核），保留内部租约记录供用户手动关闭/重新开启时按“当前仍指向本软件才处理”清理；不碰对方 7897，也不清理 Wi-Fi 上任何项。
  - 系统代理被外部关闭/改走（不再属于本软件）时只把本地状态置 `Off` 并作废内部租约记录，不调用任何 `networksetup` 写操作。
  - 日志文案更新为“看门狗只读不动系统代理配置、不抢不清理…”。
- 测试：`tests/unit.test.mjs` 看门狗断言改为严格只读（禁止 `set_system_proxy(`、`run_cmd(`、`setwebproxy*` 等写命令）；`npm test` 44/44；`cargo test` 21/21；`cargo check` 0 warning。
- 构建与部署：`npm run build`、`npx tauri build --bundles app` 成功（81.73 MiB，可执行文件 md5 `a8a90e4797cb7751798713228b2d00f6`），已部署 `~/Desktop/VueClashMimoV2.app`；已热更新数据目录 `~/Library/Application Support/VueClashMimoV2/renderer-dist`（干净构建，无探针）。
- 真机复测（05:33–05:34，Clash Verge pid 96241/内核 96248 全程未动）：Wi-Fi 空闲窗口启动 V2 → 点系统代理成功（Wi-Fi 三协议 45617，状态 active/ours，首页“已接管”）；经 45617 访问 baidu=200、gstatic=204。随后 Clash Verge guard 写回 7897：≤5 秒 V2 自动置 yielded（proxyError 显示外部 7897，UI 已让出、手动开启），Wi-Fi 保持 7897 未被 V2 改写；**看门狗日志未出现任何“释放租约/写配置”动作**；10G/Thunderbolt 未被日常开关触碰。测后已停 V2、清探针并恢复干净 renderer-dist；Wi-Fi=127.0.0.1:7897（scutil 7897，经 7897 访问 200），Clash Verge 正常。
- 构建缓存清理：测试/构建完成后按用户要求删除 `src-tauri/target`、`node_modules`、`dist`、`renderer-dist`、`src-tauri/gen` 等编译/缓存产物，仅保留源码（部署的 `~/Desktop/VueClashMimoV2.app` 与数据目录热更新文件不受影响）。

## 更新日志
- 2026-12-31 01:40 清理临时快照：删除工程内全部 `.bak-*` 改前备份 / `.backup-20261227-*` 备份目录共 121 项（其中 92 项曾被 git 跟踪，其余为忽略文件），以及家目录 `~/proxy.bak-*` 2 份；`/tmp` 无残留；Node 93/0 复跑通过。功能代码未改动，发布产物不变（桌面 v1.0.3 与 Release 一致）。
- 2026-12-31 01:28 v1.0.3：查 IP 失败/切节点/过期缓存不再把旧 IP 冒充当次结果——旧 IP 置灰标「旧结果」+ 更新时间行 + 错误同屏显示，并修复「有旧 IP 时 15 秒自动重试被守卫拦住」的 bug；真机用 300G 用尽订阅验证（失败后约 15 秒自动重试、无自动换节点、SIGTERM 清理链完整），Dock 右键菜单「退出」项截图确认（点击自动化受限，与 Cmd+Q 同走 RunEvent::Exit）；Rust 75/0/1、Node 93/0，重打包 DMG/zip 并发布 v1.0.3。
- 2026-12-30 21:15 v1.0.2：按真实服务商信号识别配额用尽（占位节点名/用量头 remaining=0/到期/403），订阅卡片红字提示、持续暂停自动换节点；修复 v1.0.1 只认 403 文本的漏检；真机用当前「流量已用完」订阅实测通过（Rust 75/0/1、Node 93/0），重打包 DMG/zip 并发布 v1.0.2。
- 2026-12-30 20:50 300G 流量用尽复盘：查清状态快照 292.5/300 GiB 已用、V1 自身账本约 1.94 GiB；新增节点 403（流量用尽/到期）识别与 10 分钟节流、暂停自动换节点、查 IP/验证文案提示（`StatsDomain.quota_403_at`、`is_quota_exhausted_line` 等）；修复启动日志误报自动重启（pid 前后比较）；新增单测；版本升 1.0.1 并重新打包 `.app`/DMG、更新桌面 App 与 GitHub Release v1.0.1；Rust 74/0/1、Node 93/0。
- 2026-12-30 20:30 关闭 Clash Verge 后接管测试：系统代理写入/事务/关闭/退出清理通过，端到端真流量因 39 个订阅节点全 503/504 未通过；修复自动切节点候选漏 `COMPATIBLE` 等内置伪节点（`is_builtin_proxy_name` + 单测），Rust 73/0/1、Node 93/0；新增 `docs/engineering/10_AUDIT_METHOD_AND_CASES.md` 审计方法报告；README 同步（未重新打包）。
- 2026-12-30 03:52 v1.0.0 真机验收（系统代理开/关、TUN 开/关实测流量、点 X 隐藏、Cmd+Q 退出清理、error.log 无新增、transactions 0 pending；测试临时文件已清理）；README 顶部当前状态同步。
- 2026-12-29 01:12 v1.0.0 最终全量检查通过（Node 93/0，Rust 72/0/1 ignored）并打包发布：arm64 `.app` 构建 + 整包 ad-hoc 签名、`hdiutil` 手工生成并校验 DMG（Tauri `bundle_dmg.sh` 因新版 macOS grep 正则报错）、桌面放置新 App、更新 `.app.zip`、提交打 tag `v1.0.0` 并创建 GitHub Release（附 DMG 与 zip）；README 当前状态与 BUG_LOG 同步。
- 2026-12-29 00:45 桌面 ClashMimoV1 审计修复批：error/core/panic 日志加 `LOG_WRITE_LOCK` 整行单次 write 修复交错乱码；`sudoers_rule_ok` 识别 v5 `Defaults!` 行 + sudoers 不可读不再误报 upgradeRequired；`migrate_state` 不覆盖用户 global/direct；系统代理异步验证文案修正 + 手动节点不被自动切换；轮询不再误报「内核已自动重启」；TUN 取消授权不残留 aborted 事务；mode/select-proxy 不再忽略内核 API 失败；traffic 去 unwrap；Rust 72/72+1 ignored、Node 93/93；README/09 文档口径清理。未重新打包、未真机。
- 2026-12-27 真机验收（01:30–01:37）：docs 13 个 md 移至 `~/Desktop/AppProject/workbuddy/VueClashMimoGPT/`（docs 原位留符号链接）；最新源码重建 `.app` 真机启动（自动起内核 45617）/退出清理通过；真机 `toggle(true)`/`tun(true)` 均被其他代理软件占用互斥保护拒绝并记录文案，Wi-Fi 系统代理 7897（Clash Verge）前后一致未抢；`link-diag` 实测出口 198.2.204.34 等成功、`global-script-status`/脱敏诊断包导出（0600）通过；发现并修复 `helper_integrity_report` 字段反转 bug 与单测写真实日志 bug；cargo 51/51（+1 ignored 真机用例通过）、node 61 项 60 过 1 skip。
- 2026-12-27 收尾批（源码+本地单测，按用户要求不做真机/长测）：app.rs 物理拆分为 src/app_parts/ 13 个领域片段（include! 同模块零行为变动，展开等于原文）；P0-001 收窄 `state`/`proxies`/`rules-info` 的 Shared 锁持有时长（锁内只取快照，脱敏/配置构造/静态节点表移到锁外）；P1-002 真实 Vue 渲染故障注入测试在 `npm ci` 后通过（devDependencies 补 `@vue/compiler-sfc`）；cargo 47/47、node 无依赖 60+1skip / npm ci 61/61。
- 2026-12-26 第六批修复（续）：P1-001 请求级幂等（后端 requestId 在途拒绝/完成重放结果/5 分钟缓存、前端超时重试复用同一 requestId）；`bridge` 增加 `request_id: Option<String>` 参数。cargo 47/47、node 61 项 60 过（1 skip）。
- 2026-12-26 第五批修复（续）：P0-003 加入 `stateRevision`（四条落盘路径单调 +1，回滚取 max+1 不倒退，迁移补 0）；P0-006 特权助手命令统一 20 秒硬超时 `run_tun_helper`、抽 `is_own_core_cmdline` PID 复用保护、补超时 kill+wait 回收行为测试。cargo 46/46、node 60 项 59 过（1 skip）。
- 2026-12-26 第四批修复（续）：写命令全局互斥 `MUTATE_OP_LOCK`（防 dispatch 失败回滚并发命令的修改）；后台写盘改在保存锁内取最新快照（防丢更新）；抽 `write_panic_diagnostics`/`catch_dispatch_panic`/`spawn_supervised_with`/`restore_state_at` 并补 5 个 Rust 行为测试；前端写通道超时提示「结果未知」。cargo 43/43、node 60 项 59 通过（1 skip）。
- 2026-12-26 按 09 清单继续修复（14:xx，源码+本地单测，未真机）：P0-001 后台写盘移出 Shared 锁、P0-007 移除逐行未监听 log emit、P1-003 同 URL 并发下载互斥、P0-002/P0-001/P0-007 补 4 个 Rust 行为单测（锁中毒只报一次、截断轮转保留 inode、候选提交过期拒绝/写盘失败回滚、并发下载互斥）；cargo 37/37、node 58/58（1 skip）。
- 2026-12-25 看门狗严格只读（05:34）：移除 `watchdog_loop` 内两处 `set_system_proxy(false)` 写调用，外部占用/外部关闭时只更新状态（Yielded/Off）与内部租约、清终端、关自有 TUN，绝不写 Wi-Fi 代理配置、不抢不清理；测试锁死看门狗不得调用 `set_system_proxy`/`networksetup` 写命令；npm 44/44、cargo 21/21、release md5 `a8a90e4797cb7751798713228b2d00f6` 已部署 Desktop 并热更新 renderer-dist；真机 CV 占 7897：V2 窗口期打开 45617 联网 200/204，被 guard 改回后 ≤5 秒让出且不写配置，CV 进程未动；测后已清理编译/缓存仅留源码。
- 2026-12-25 代理互斥规范（00:26）：新增 `ProxyState` 五态状态机（替代 `desired_proxy` 布尔）、`ProxyLease` 租约（只关仍指向本软件端口的租约服务/协议，CV 的 7897 不动）；开启强制实时探测主用服务、写前写后确认、变化回滚，不再遍历全部服务；外部占用/TUN（新增 IPv6 路由、系统 VPN 与进程归属判定）→ 拒绝开启/让出 Yielded，外部释放只提示不自动恢复，必须手动点击重新检查；新增 `proxy-leftovers` 只读诊断 + `cleanup-proxy-leftovers` 确认清理（设置页入口）；`config_tx` 全局事务锁 + 指纹提交后更新；前端首页显示主用服务/代理归属/V2 状态/手动开启提示；单测 npm 44/44、cargo 21/21、release 81.73 MiB md5 `7f23b07865a71dfa788934ca2135d619`；真机：Verge 占 7897 时拒绝、释放后 ≥60s 不自动恢复、空闲窗口打开 45617 联网 200/204、被 guard 改回后 ≤5s 让出不杀内核、手动关闭只关 Wi-Fi、旧版 10G/Thunderbolt 45617 由诊断清理，CV 进程/配置/端口全程未动。
- 2026-12-24 V2 与 Clash Verge 互斥：其他软件活着占用主用服务系统代理/其 TUN 接管时，打开系统代理与 TUN 直接拒绝并显示原因；看门狗改 5 秒被动同步，占用或外部关闭即让出（只关本软件代理、TUN 同步关闭，不抢回、不杀内核）；state 增 systemProxyOwner/Other，首页提示“被其他代理软件占用”；真机点测双向互斥通过（单测 44/44、cargo 18/18，md5 `4cf8d8bd636cfd770e069755c833004e`）。
- 2026-12-24 核心三件事与多网卡修复：热重载后 apply_selection 保留所选节点/智能分组切节点落盘；查 IP 与接管验证改走系统代理同一 mixed 端口并移除 ip-check；系统代理打开直接接管无确认框（删 ConfirmDialog/toggle-force/CONFLICT）；新增主用网络服务判定（active_service_name/ProxyOwner），看门狗 2 秒只读主用服务、被改走/关闭即重新接管；set_system_proxy 差异写+回读补写 4 轮；启动/退出竞态防孤儿内核；真机点测系统代理/三模式/TUN/退出全通过（单测 44/44、cargo 17/17）。
- 2026-12-23 全量扫描修复：state 原子写、订阅脏规则跳过、sidecar 空行不断流、自动拉起退避、只关指向本软件代理、退出并行清理、V1 种子热重载、内核配置保护、热更新限流+单实例 nonce、core_running 免 fork、前端业务错误不弹框、最小窗两列；TUN 助手 v3 硬化并兼容老 v1/v2 免密；真机点测系统代理/TUN/联网/退出通过（单测 42/42、cargo 17/17）。
- 2026-12-22 TUN/系统代理/内核/退出修复：TUN 失败只回滚不杀内核不动系统代理、关 TUN 确认 utun/分流路由撤掉、TUN 全程无弹框；失效本机代理端口不算冲突、关闭不还原旧快照；cleanup 8 秒；SIGTERM/SIGINT/SIGHUP 兜底清理；真机点测通过（单测 41/41、cargo 15/15）。
- 2026-12-22 代码扫描修复：终端环境变量清理 panic 修复、state.json 损坏备份提示、配置临时文件并发唯一化与原子回滚、自动切节点守卫复位、热更新路径防符号链接越界与根路径修复、子进程回收。

## 2026-12-26 工程恢复检查点：V1.0 主修复总清单
- 用户说明没有更新 ZIP，要求根据目前进度重新交付，并明确未完成事项所在文件。
- 恢复基线采用 Library 中可访问的 `VueClashMimoV2-fault-isolation-candidate.zip`（2026-12-25 13:45 左右的候选工程）。本轮检查确认该包包含完整项目源码与既有 `BUG_LOG.md`，但没有 `docs/engineering/09_MASTER_REMEDIATION_BACKLOG.md`。
- 新增 `docs/engineering/09_MASTER_REMEDIATION_BACKLOG.md`，作为跨聊天窗口唯一未完成事项入口，区分 P0/P1/P2/P3，并列明核心文件和下一批执行顺序。
- 重要恢复差异：当前可恢复 `app.rs` 中 `delay_all` 仍使用裸 `std::thread::spawn` 且忽略 join 结果；`trigger_node_switch` 仍使用裸 `std::thread::spawn`。因此此前聊天回复中关于这两处线程创建失败已修复的描述，不能在此恢复基线中确认，现重新列为未完成，避免错误声称已合入。
- 当前代码仍可见系统代理 ProxyLease/状态机、看门狗只读约束、TUN 外部接管检测等既有实现；这些以本 ZIP 内源码和历史真机日志为依据保留，不在恢复时回退。
- 本轮仅恢复工程管理清单与状态说明，没有声称完成新的 Rust 运行时修复。未执行 Rust 编译、Cargo 测试、macOS 真机测试或长时间运行测试。

## 2026-12-26 第一批 P0 修复（按 09 清单顺序，源码 + Rust/Node 测试，未做真机）
- 编译前置修复：恢复包 `infra_config()` 被截成 `json!({...}))`（裸 Value 且多一个右括号），整个 Rust 工程原本无法编译；补回 `Ok(...)` 包装。
- P0-005 后台线程：新增 `spawn_named/spawn_named_value`（`thread::Builder` 命名 + 失败返回错误）、`spawn_supervised`（`polling_loop`/`watchdog_loop` 用 `catch_unwind` 托管，panic/意外返回写 error.log 后按 2/4/8/16 秒退避重启，退出中不再重启）、`panic_payload_text`。`delay_all` 创建失败/join panic 进入基础设施失败清单；`trigger_node_switch` 创建失败立即复位 `node_switching` 并记 error；`download_test`、`query_proxy_ip_once` 创建失败/线程 panic 计入失败原因；内核日志管道读线程创建失败直接杀子进程并报错；热更新服务/轮询、单实例监听、终端信号清理、启动恢复、关闭兜底、退出清理线程创建失败均有明确日志或降级路径（退出清理失败立刻回报不干等 8 秒）。`bridge` 对 dispatch panic 记录并尝试回滚状态。`Cargo.toml` release 由 `panic = "abort"` 改为 `"unwind"`，否则 release 下监督器与 catch_unwind 无效。
- P0-002 锁中毒策略：新增 `lock_bg(&SharedState)`：后台/分支路径统一恢复使用内部 `Shared`（记一次 error.log），`dispatch` 入口与 `state` 查询保持 fail-closed；替换 155 处 `lock().unwrap()`；`ProxyBusyGuard::drop`、`SwitchGuard`、`node_switching` 复位改用 `lock_bg`，锁中毒时不再让 `proxy_busy` 永久为 true。
- P0-006 命令超时：`run_cmd` 统一走 `run_cmd_timeout` 默认 10 秒上限（非零退出返回错误文本含退出码与 stdout）；交互式 `osascript` 单独走 `run_cmd_interactive` 不设超时；`run_cmd_timeout` 的输出读线程改用 Builder，创建失败立即杀子进程并报错。新增单测 2 个（非零退出、超时路径）。
- P1-006 TUN/助手：助手 v4 脚本 `start` 在目录属主/权限校验之后，用 `set -C`（O_EXCL）独占创建缺失的 `core.log` 并 chown 给用户，日志被轮转/删除瞬间不再直接启动失败；`verify_tun_takeover` 在 `state.ipv6=true` 时同时验证 IPv6 路由走同一 utun。
- P0-009/P1-004 节点选择与自动切换：`apply_selection` 每处 `core_api` 结果都检查并写 error.log（失败不再静默）；`pick_fastest_alive_excluding` 记录所有写入错误、回读确认 `PROXY→订阅分组→目标节点` 后才落盘 state（并写 `selectionSource=auto`）；`trigger_node_switch` 新增「手动选择不被自动覆盖」：`selectionSource=manual` 时只限频提示不切换，且内核真实链路不在「全球智能」自动池时也不越权改写。
- P0-008 panic 诊断：`run()` 最先安装 panic 钩子，直接追加写 `logs/panic.log`（1MB 轮转）和 `logs/error.log` 的 `[PANIC]` 行，不取 Shared 锁，保留默认 stderr 输出。
- 验证：临时副本补齐占位 `renderer-dist`/`core` 后 `cargo test --offline` **33/33 通过、0 warning**；`node --test tests/*.test.mjs` **58 通过 / 0 失败 / 1 跳过**（3 条源码正则断言随新实现更新）。真机与 24/48/72 小时长测未做。

## 2026-12-26 第二批修复（P0-001 锁范围 / P0-007 日志上限 / P1-001 / P1-003）
- P0-001 全局锁内慢操作：新增 `commit_state_guard`（dispatch 17 处）与 `commit_candidate_state`（settings / save_kernel_config / save-global-extend 及其回滚）：先释放/不长持 `Shared` 锁，再在 `STATE_SAVE_LOCK` 保护下取最新内存状态快照写盘（fsync/rename 不再阻塞 UI 轮询与看门狗）；并发命令用旧快照覆盖新状态的丢更新由「保存锁内取最新快照」与候选状态等值校验避免，失败时恢复内存原值。锁定顺序统一为 `STATE_SAVE_LOCK → Shared`；`restore_state` 同步调整为先取保存锁再取状态锁。后台 `save_state_logged` 仍在锁内写盘（剩余项）。
- P0-007 日志上限：新增 `rotate_log_copy_truncate`（先拷 `.1` 再截断，保留 inode，适配 root 内核 `>> core.log` 常驻 fd；rename 式轮转会让 root 继续写 `.1` 且新 core.log 收不到日志）。`push_log` 轮转改为截断式；`polling_loop` 每秒检查并轮转 `core.log`/`error.log`（5MB）；`error.log` 直接追加路径同步轮转；`traffic.log` 超 32MB 停止追加；`tail_core_log_for_dial_timeout` 单次最多读 512KB 防瞬时内存尖峰。
- P1-001 IPC 校验与超时：`settings` 非对象参数直接拒绝（旧行为：写盘并报成功）；`delete-rule` 拒绝空规则；`save-traffic-log` 只接受字符串且 ≤32MB（旧行为：非字符串被当空串直接清空账本）；前端 `App.vue` 增加按通道超时表：`speedtest` 60s、`delay` 90s、`import-sub` 60s、`refresh-sub` 90s、`proxy-info` 30s、`geo-update` 60s，其余保持 20s、`state` 8s（避免前端先超时而后端仍提交造成“结果未知”）。
- P1-003 订阅刷新竞态：`refresh-sub` 下载完成后若订阅已被删除则报错不写盘（旧行为：保存旧列表并谎报「已刷新」），改名后返回当前名称。
- P0-004 终端注入失败可感知：`set_terminal_env` 写 `.zshrc`/`.bashrc` 的 tmp/rename 失败不再返回成功文案，改为明确失败原因。
- 验证：临时副本 `cargo test --offline` **33/33 通过，0 warning**；`node --test tests/*.test.mjs` **58 通过 / 0 失败 / 1 跳过**（更新 3 条随实现变化的源码契约断言）。

## 2026-12-26 第三批修复（P0-001 后台写盘 / P0-007 逐行 emit / P1-003 并发互斥 / 行为测试）
- P0-001 后台写盘移出锁：新增 `persist_after_unlock(sh, context)`（先克隆 state 快照并 `drop(sh)` 释放 `Shared` 锁，再 `save_state_logged` 写盘）。替换 5 处锁内 `save_state_logged(&sh.state, …)`：`pick_fastest_alive_excluding` 自动切换落盘、`start_core_inner` TUN 启动失败回滚关闭、TUN 学习域名写 `forcedProxyApps/customRules`、`watchdog_loop` 检测外部代理占用时关闭 TUN、启动恢复种子订阅下载写回。文本内仍保留 `save_state_logged` 调用约定，行为上不再持锁 fsync。
- P0-001 可测性：抽出 `commit_candidate_state_at(path, shared, expected, next)`，生产路径 `commit_candidate_state` 仍用 `state_file()`；单测用临时目录，不碰真实数据目录。
- P0-007 未监听事件：前端 `src/` 内没有任何 `window.api.on(...)` 订阅，`push_log` 逐行 `app.emit("log", …)` 只做无用的 JSON 序列化与跨 webview 发送（debug 级别下放大明显）；移除该 emit，日志仍写 `core.log` 与内存 `logs`（UI 走 state 轮询）。
- P1-003 并发订阅刷新：新增 `SUB_DOWNLOAD_INFLIGHT` + `SubDownloadGuard`（按订阅 URL 去重，Drop 时释放）。`import-sub` 与 `refresh-sub` 在 `download_sub` 前获取，同 URL 并发时后者直接返回「…正在进行中，请等当前操作完成后再试（未重复提交）」；不同 URL 或前一次结束（含失败/panic）后可正常再执行。
- 行为测试（Rust，`cargo test --offline`）：新增 4 个
  - `poisoned_lock_recovers_and_reports_only_once`：持锁 panic 中毒后 `lock_bg_with` 能拿回内部状态、上报回调只触发一次，且底层锁仍保持中毒（dispatch 仍 fail-closed）。为此把 `lock_bg` 拆为 `lock_bg_with(shared, on_first_poison)`，生产 `lock_bg` 传入写 error.log 的回调。
  - `rotate_log_copy_truncate_backs_up_and_keeps_inode`：超限时 `.1` 备份原 200 字节、主文件截断为 0 且 inode 不变；未超限不轮转。
  - `commit_candidate_state_checks_expected_and_rolls_back_on_write_failure`：正常提交内存/磁盘一致；期望值过期拒绝且不写盘不改内存；写盘失败返回「保存失败，操作未确认成功」并回滚内存。
  - `concurrent_same_url_download_is_rejected_and_released_on_drop`：同 URL 第二次 acquire 报「正在进行中」，不同 URL 不受影响，drop 后可再次获取。
- 验证：临时副本（`/tmp/v2gpt-check` + `CARGO_TARGET_DIR=/tmp/v2gpt-target`）`cargo test --offline` **37/37 通过、0 warning**；`node --test tests/*.test.mjs` **59 项 / 58 通过 / 0 失败 / 1 跳过**（`pick_fastest_alive_excluding` 落盘断言更新为 `persist_after_unlock(sh, "background-or-best-effort state update")`）。真机 / 24–72h 长测仍未做。

## 2026-12-26 第四批修复（命令级互斥 / 后台写盘丢更新 / 行为测试补齐）
- P0-001/P0-003 写命令全局互斥：新增 `MUTATE_OP_LOCK` + `MutateOpGuard::acquire`（`try_lock`，冲突返回「另一个写操作正在进行中（系统代理/TUN/设置/订阅管理等），请等它完成后再试（本次操作未执行、未提交）」）和 `is_mutating_channel`（46 通道中 23 个写命令取锁、23 个读命令不取锁，90 秒测速不阻塞界面轮询）。在 `dispatch` 读取 `previous_state` 之前取锁并持到失败回滚结束。修复隐患：原 dispatch 末尾「任何分支失败且 state 改变即 `restore_state(previous_state)`」在并发命令下会把另一个已成功命令的修改一起回滚。
- P0-003 后台写盘丢更新：`persist_after_unlock(shared, sh, context)` 不再「持锁克隆快照→放锁→写盘」，改为先释放 Shared 锁，再在 `STATE_SAVE_LOCK` 内重新读取当前最新内存状态并写盘（锁序 STATE_SAVE_LOCK→Shared 与 `commit_state_guard` 一致）。修复隐患：克隆与写盘之间若有 IPC 提交新状态，旧快照后写会把新状态从磁盘覆盖掉。删除已无引用的 `save_state_logged`，错误写出抽 `log_state_persist_error`；调用点 5 处同步更新（watchdog 处 `&shared`、startup 闭包处 `&s3`）。
- P0-005 行为测试：`spawn_supervised` 拆 `spawn_supervised_with(shared, name, body, backoff_base, report)`（生产 backoff_base=2 → 2/4/8/16 秒；测试用 0 不睡眠并注入上报回调避免写真实日志）；新增 `supervised_thread_restarts_after_panic_and_stops_when_quitting` 验证 body panic 后上报一条 error 级「异常（panic：…），0 秒后自动重启（第 1 次）」并重启第 2 次，置 `quitting` 后退出且不再重启。`bridge` 的 panic 捕获/回滚抽为 `catch_dispatch_panic(shared, channel, state_before_call, path, f)`，新增 `catch_dispatch_panic_returns_error_and_rolls_back_state` 验证 panic 转通道错误文案、内存与磁盘都恢复为调用前快照、正常返回透传。
- P0-008 行为测试：panic 钩子写入逻辑抽 `write_panic_diagnostics(logs_dir, stamp, thread, loc, msg)`，新增 `write_panic_diagnostics_records_both_logs_and_rotates_panic_log` 验证 panic.log 与 error.log `[error] [PANIC]` 行双写、panic.log 超 1MB 轮转 `.1` 且只保留最新一条。
- P0-003 行为测试：`restore_state_at(path,…)` 新增 `restore_state_at_restores_memory_and_disk_or_refuses_partial_restore` 验证内存+磁盘同时恢复；写盘失败且磁盘不是原快照时报错且不改内存。`restore_state` 保留原签名（Node 契约断言）。新增 `background_persist_uses_fresh_snapshot_under_save_lock` 与并发 `commit_candidate_state_at` 竞争，验证最终磁盘=最新内存、不被旧快照覆盖。
- P1-001 超时语义：`src/ipc-client.js` 新增 `WRITE_CHANNELS`、`isWriteChannel`、`timeoutError`：写通道超时错误为「IPC … 超过 N 秒未响应；写操作结果未知（后端可能已执行并保存），请等待几秒后刷新状态核对，不要立即重复提交」，只读通道为「（只读查询超时，可稍后重试）」；`tests/fault-isolation.test.mjs` 新增用例覆盖写/读分类与两种文案。Rust `ipc::classify_error` 将「另一个写操作正在进行中」归类 `CONFLICT`。
- 验证：临时副本 `cargo test --offline` **43/43 通过、0 warning**；`node --test tests/*.test.mjs` **60 项 / 59 通过 / 0 失败 / 1 跳过**（新增 Node 用例 1 个，更新 `pick_fastest_alive_excluding` 落盘断言为 `persist_after_unlock(shared, sh, …)`）。真机 / 24–72h 长测仍未做。

## 2026-12-26 第五批修复（P0-003 stateRevision / P0-006 助手超时与 PID 复用）
- P0-003 stateRevision：state.json 新增 `stateRevision` 字段（`STATE_REVISION_KEY`、`state_revision_of`、`bump_state_revision`）。四条落盘路径接入：
  - `commit_state_guard`：保存锁内对内存 state +1 后取快照写盘（内存与磁盘一致）；
  - `commit_candidate_state_at`：候选状态先 +1 再等值校验/写盘，写盘失败回滚仍回到原 expected；
  - `persist_after_unlock_at`：保存锁内对最新内存 +1 再写盘（与「取最新快照」同一次持锁）；
  - `restore_state_at`（回滚）：取 `max(当前内存, 回滚目标) + 1`，保证 revision 只增不减、旧快照不能把代次拉回去；写盘失败且磁盘仍是旧快照时内存回到 `previous`，与磁盘保持一致。
  - `migrate_state` 对旧状态补 `stateRevision=0`；`load_state_recover` 恢复写回前 +1。
  - 新增行为测试 `state_revision_increments_on_candidate_restore_and_background_writes`；同步更新提交/恢复/panic 回滚/后台并发落盘 4 个既有测试的期望值（提交成功后带 `stateRevision`）。

- 行为测试：更新提交/候选提交写盘失败回滚/恢复/panic 回滚/后台并发落盘 4 个既有测试的期望值（提交成功后带 `stateRevision`），新增 `state_revision_increments_on_candidate_restore_and_background_writes`。
- P0-006 助手超时：`run_cmd` 默认 10 秒对特权助手偏短（stop 每轮等内核退出约 5 秒并可能 KILL 重试，start 需拉起 root 内核），抽取 `run_tun_helper(args)` 统一 `sudo -n <helper> …` + `TUN_HELPER_TIMEOUT_SECS = 20` 硬超时；7 处调用点（stop×4、status×1、start×1、v1/v2 legacy×1）全部替换。
- P0-006 PID 复用保护：抽出 `is_own_core_cmdline(cmd)`（同时含 `mihomo` 与 `VueClashMimoV2` 才当作本应用残留内核，Clash Verge / V1 / 其它 mihomo 不动），新增行为测试 `stale_core_pid_match_only_accepts_own_mihomo`。
- P0-006 子进程回收：`system_command.rs` 新增 `timeout_kills_and_reaps_child_then_returns_promptly`（`sleep 30` + 1 秒超时：立即返回「命令执行超时…超过 1 秒」，子进程被 kill+wait 回收，`ps` 查不到）。
- 验证：临时副本 `cargo test --offline` **46/46 通过、0 warning**；`node --test tests/*.test.mjs` **60 项 / 59 通过 / 0 失败 / 1 跳过**（更新 TUN 助手/回收 2 处契约断言以匹配 `run_tun_helper` 与 `is_own_core_cmdline`）。真机/长测按用户要求不做（避免与 Clash Verge 争抢端口）。

## 2026-12-26 第六批修复（P1-001 写请求幂等与超时对账）
- 后端请求级幂等（`app.rs`）：
  - `WRITE_REQUEST_CACHE`（`Mutex<Option<WriteRequestCache>>`，含 in-flight 集合与完成结果队列，TTL 5 分钟、最多 64 条）；`validate_request_id` 只接受 1–128 位字母数字与 `- _ . :`；
  - `claim_write_request` 返回 `New` / `Replay(Result)` / `InFlight`；`finish_write_request` 记录成功或失败结果（失败也重放，避免重试二次执行副作用）；
  - `execute_write_request(channel, request_id, f)`：无 requestId 或只读通道直接执行；同 ID 在途返回「请求 … 仍在处理中（…），请等待完成后刷新状态核对，不要重复提交」；已完成返回缓存结果；闭包 panic 也保证释放 in-flight 并记录错误结果；
  - `bridge(channel, arg, request_id: Option<String>, state)`：写通道（`is_mutating_channel`）走 `execute_write_request` 包住原 `catch_dispatch_panic(dispatch)`，读通道行为不变。
- 前端（`src/ipc-client.js`、`src/main.js`）：
  - `newRequestId()`（优先 `crypto.randomUUID`，回退时间戳+序号+随机）；每次写调用生成 requestId，读通道传 `null`；
  - 写调用超时（结果未知）后，同一 `channel + 参数` 的重试在 5 分钟内复用同一个 requestId，让后端返回缓存结果或「仍在处理中」完成对账；成功或非超时失败即清掉复用记录；普通重复提交（成功后再次保存）仍生成新 ID；
  - `window.api.invoke(ch, arg, requestId)` 透传 `{ channel, arg, requestId }` 到 `bridge`。
- 行为测试：
  - Rust `write_request_replay_is_deduplicated_and_inflight_duplicate_is_rejected`：同 ID 只执行一次并重放同一结果、在途重复返回冲突且不执行、不同 ID 正常执行、非法 ID 拒绝且不执行、失败结果重放；
  - Node `timed-out write retry reuses the same requestId for backend reconciliation; normal writes get fresh ids`：超时后重试复用同一 requestId、成功后再次提交生成新 ID、只读通道不带 requestId。
- 验证：临时副本 `cargo test --offline` **47/47 通过、0 warning**；`node --test tests/*.test.mjs` **61 项 / 60 通过 / 0 失败 / 1 跳过**。


## 2026-12-27 收尾批（app.rs 拆分 / P0-001 锁范围 / P1-002 真实 Vue 测试）
- `app.rs` 拆分（P3）：原 6358 行单文件按领域拆到 `src-tauri/src/app_parts/` 13 个片段：
  `base.rs`（Shared/路径/端口/YAML 解析/订阅辅助）、`state_persist.rs`（保存/提交/恢复/迁移/加载）、`traffic.rs`、`log_and_threads.rs`（日志轮转/锁策略/监督线程/panic 钩子）、`config_and_core.rs`（规则/配置生成/校验/write_config/HTTP controller 客户端/core_running）、`proxy_system.rs`（系统代理租约/冲突检测/终端注入）、`node_switch.rs`（测速/自动切换/apply_selection）、`core_tun.rs`（端口回收/特权助手/内核启停/TUN 校验/polling/watchdog）、`probe_network.rs`（订阅下载/吞吐测速/出口 IP/网络信息）、`ipc_dispatch.rs`（46 通道 dispatch/settings/规则/节点详情/剪贴板）、`hot_update.rs`、`bridge.rs`（panic 回滚/写请求幂等/单实例/退出清理）、`lifecycle.rs`（信号/run/cleanup）。
  `app.rs` 保留 import、include! 清单、`#[cfg(test)] mod tests`。采用 `include!` 展开在同一模块作用域：所有私有项/锁 static 不需要 pub(super)，零行为变化；拆分顺序与原文件完全一致，Node 契约测试读取 `app.rs` 时按 include 顺序展开即得原文（unit.test.mjs 的 `read` 与 fault-isolation.test.mjs 的 backend 读取已同步）。
- P0-001 锁范围继续收窄（不改变单锁结构，减少热点持锁时间）：
  - `state` 通道：锁内只复制 state 浅字段（跳过 subscriptions/subscription 原始大字段）、做订阅脱敏（丢弃 raw/URL）、取 run snapshot/speed/traffic 快照；锁外拼装整个响应对象，不再持锁构造 JSON/遍历。
  - `proxies` 静态兜底：先在锁内克隆 state 快照，释放锁后再调用 `static_proxies`（避免大订阅 YAML 解析占着 Shared 锁）；`select-node` 的静态兜底同样改为快照后锁外解析。
  - `rules-info`：锁内只取 state 快照，规则展开/分组统计全部在锁外完成。
  - 对应 Node 契约断言更新：`run_snap = sh.run.snapshot(sh.core_pid)`（锁内快照）+ `out.insert("runState".into(), run_snap)`（锁外拼装）。
- P1-002 真实 Vue 渲染故障注入测试：`package.json` devDependencies 补 `@vue/compiler-sfc ^3.5.13` 并基于原 lock 重新生成 `package-lock.json`（保留全部依赖，非裁剪锁）；干净临时目录 `npm ci` 后 `node --test tests/*.test.mjs` **61 项全过 / 0 跳过**（`real PageErrorBoundary contains a child render exception...` 通过；此前因缺依赖跳过）。工程目录不保留 node_modules。
- 验证：临时副本 `cargo test --offline` **47/47 通过、0 warning**；`node --test tests/*.test.mjs`（工程目录无依赖）**61 项 / 60 通过 / 1 跳过**，临时目录 npm ci 后 **61/61**。按用户要求本版不做真机与 24–72h 长测（避免与 Clash Verge 争抢端口）。

## 2026-12-27 事务编排与 P2 诊断批次（#事务补偿 #脱敏 #诊断包 #P2 #P0-004 #globalScript）
- 新增 `src-tauri/src/app_parts/tx.rs`（P0-003/P0-004）：
  - `TxRun` 事务记录落盘 `data_dir/transactions.json`（原子写、最多 40 条/保留 7 天，未完成记录永不清理），记录 `id/op/status/stateRevision/stateDigest/summary/steps/failedStep/compensation/compensationOk/recovery`；
  - `TxRun::Drop` 未显式收尾标记 `aborted`；`commit()` 置 `committed`；`fail()` 补偿完整置 `compensated`、不完整置 `rollback_incomplete`；
  - `run_tx_compensation` 逆序执行补偿并捕获 panic，逐项记录成功/失败，任何失败不得伪装成功；
  - `tx_commit_and_reload` 订阅写操作统一「热重载成功才提交；失败回滚 state 再按旧配置重载」；
  - `recover_pending_transactions`/`tx_recover_one` 按事务类型做核对性恢复（open-proxy/close-proxy 释放租约与终端注入、tun-toggle 校验/回滚 TUN、settings/kernel-config/global-extend/sub-update/core-start 热重载并按需重新接管系统代理、autostart 同步），未知类型保持 `recovery_failed` 不伪装成功；
  - 启动线程先执行 `recover_pending_transactions` 并把结果写入日志。
- 接入事务的写路径：`start_all`(open-proxy)、`stop_system_proxy_only`(close-proxy)、`start_core`(core-start)、`tun` 分支(tun-toggle)、`settings`(autostart/端口/热重载)、`save_kernel_config`、`save-global-extend`、`import-sub`/`refresh-sub`/`delete-sub`(sub-update)。
- 新增 `src-tauri/src/app_parts/diagnostics.rs`（P2-001~P2-005）：
  - `link-diag`：本地端口 → 代理 HTTPS → 出口 IP → 节点延迟 3 次趋势 → 最近测速吞吐，明确不承诺 YouTube 等第三方 CDN 4K；
  - `node-health`：configured/reachable/proxy_https/exit_ip/throughput 分层，仅当前节点实测出口，非当前节点标 unverified，不切节点；
  - `global-script-status` 与 `save-global-extend`：`globalScript` 当前 mihomo 不执行，保存返回与编辑提示明确「仅保存文本、不生效」；
  - `helper-integrity`：只读检查 TUN 助手/内核副本/ sudoers 的属主、权限、版本、SHA-256 与最小权限规则（仅允许 start/stop/status 三条精确命令）；
  - `diagnostics`/`export-diagnostics`：脱敏诊断包（URL 仅留 scheme://host 且去除 user:pass、Bearer/secret/token/password 赋值、邮箱、订阅 raw/URL 不导出），导出到 `data_dir/diagnostics/` 0600、仅保留最近 10 份。
- IPC：`CHANNELS` 由 46 扩到 54（新增 `tx-status`/`tx-retry`/`link-diag`/`node-health`/`helper-integrity`/`global-script-status`/`diagnostics`/`export-diagnostics`），同步 `dispatch`、`is_mutating_channel`（`tx-retry`/`export-diagnostics` 为写命令，其余只读）、`ipc-client.js` `WRITE_CHANNELS`、`docs/engineering/02_IPC_API_CONTRACT.md` 与通道数测试。
- 前端：`SettingsPage.vue` 新增「事务与诊断」卡片（未完成事务查看/重试、链路诊断、节点健康分层、助手完整性、globalScript 能力说明、导出脱敏诊断包），全部只读或显式按钮，不自动抢占用/改开关；`App.vue` 编辑器 `script` 提示改为诚实声明不生效。
- 测试：Rust 新增 `tx_records_commit_abort_failure_compensation_and_trim`、`tx_recovery_clears_settings_when_core_stopped_and_keeps_unknown_failed`、`diagnostics_redaction_helpers_hide_secrets_and_sudoers_requires_minimal_rule`，临时副本 `cargo test --offline` **50/50 通过、0 warning**；`node --test tests/*.test.mjs` **61 项 / 60 通过 / 0 失败 / 1 跳过**（无 node_modules 环境，Vue 故障注入用例跳过）。按用户要求不做真机校验与 24/48/72h 长测。

补充（2026-12-27）：`mode`、`select-node`、`select-proxy`、`add-rule`、`delete-rule`、`restore-rules` 已逐条接入 `tx.rs` 事务（状态提交 + 内核调用失败回滚状态并按旧配置热重载 + 成功提交，恢复逻辑覆盖这些 op）；cargo test 50/50、node test 60/61（1 skip）。

## 2026-12-27 真机验收批次（#真机验收 #互斥保护 #helper完整性 #单测隔离 #文档归档）
- 文档归档：`docs/` 下 13 个 md（engineering 10 个 + docs 3 个）移动至 `~/Desktop/AppProject/workbuddy/VueClashMimoGPT/`（平铺）；工程 `docs/` 原路径保留符号链接，Node 契约测试读取路径与 README 引用保持有效。
- 真机构建：`/tmp/v2gpt-build`（最新源码 + 复用 `/tmp/v2ci/node_modules`、`VueClashMimoV2/core` 与 release 缓存）执行 `tauri build --bundles app` 成功：`VueClashMimoV2.app` 83.92 MiB（`~/Desktop/VueClashMimoV2/src-tauri/target/release/bundle/macos/VueClashMimoV2.app`）；修复后重建最终版一次。
- 真机环境：macOS arm64；主用网络服务 Wi-Fi（设备 en1，默认路由 192.168.5.1）；Clash Verge 运行中（clash-verge + verge-mihomo），Wi-Fi Web/HTTPS/SOCKS 均指向 `127.0.0.1:7897` 且端口存活（`other_live_proxies` 判定 HTTPS/SOCKS/Web 三项 7897 占用）。
- 真机启动/退出（最终版 .app）：
  - 启动后自动起内核（包内 `Resources/core/mihomo-darwin-arm64`，监听 `127.0.0.1:45617`），core.log 记「内核已启动（内核常驻，系统代理未开、TUN未开）」；Wi-Fi 系统代理保持 7897 未改；
  - `kill -TERM` 后 core.log 记「收到退出信号（SIGTERM/SIGINT），退出前清理：关系统代理、停内核」，应用与内核进程均退出、45617 端口释放、Wi-Fi 代理仍为 127.0.0.1:7897、`~/.zshrc`/`~/.bashrc` 无 vueclashmimo 注入标记（0）。
- 真机打开系统代理 / TUN 验收（`#[ignore]` 真机测试 `real_machine_acceptance_other_proxy_occupancy_is_guarded`，在真实 `state.json` 与真实 Wi-Fi 服务上调用 `dispatch`）：
  - `state`：`systemProxyOwner=other`，`systemProxyOther=127.0.0.1:7897（HTTPS）、127.0.0.1:7897（SOCKS）、127.0.0.1:7897（Web）`；
  - `toggle(true)` → 失败记录：`系统代理未打开：其他代理软件正在使用系统代理（HTTPS 127.0.0.1:7897、SOCKS 127.0.0.1:7897、Web 127.0.0.1:7897）。本软件与它互斥、不能同时打开，本次未改动任何系统代理设置；请先关闭对方的系统代理/TUN（或退出该软件）后再试`；
  - `tun(true)` → 失败记录：`TUN 未开启：其他代理软件正在使用系统代理（HTTPS 127.0.0.1:7897、SOCKS 127.0.0.1:7897、Web 127.0.0.1:7897）。本软件与它互斥、不能同时打开，本次未改动 TUN 与系统代理设置；请先关闭对方的系统代理/TUN（或退出该软件）后再试`；
  - 断言操作前后 Wi-Fi Web/HTTPS/SOCKS 三项完全一致（仍是 127.0.0.1:7897）：**未覆盖/未抢 Clash Verge 写好的 Wi-Fi 代理**；
  - 两次拒绝均发生在写系统代理与 `tx_begin` 之前，属既有互斥保护的设计内拒绝，不留未完成事务（`tx-status`：`pendingCount=0`、`recent=1`，该 1 条为启动内核的 `core-start` `committed`，记录见 `data_dir/transactions.json`）；
  - 未验证「关闭 Clash Verge 占用后成功打开系统代理 / TUN 实际接管」路径（TUN 还涉及管理员权限升级 v4 助手，见下）。
- 真机只读诊断验收：
  - `link-diag`：本地端口 `127.0.0.1:45617` ok；经 127.0.0.1:45617 的代理 HTTPS 出口查询成功（3038ms，复跑 2679ms）；出口 `198.2.204.34` San Jose, United States（`Ghepler › 美国硅谷8`，AS54600 PEG TECH INC）；节点延迟连续 3 次成功 199/208/220ms（复跑 190/225/229ms），jitter 21/39ms；throughput `unverified`（未测速）；note 明确不承诺 YouTube 等第三方 CDN 4K；
  - `global-script-status`：`supported=false`、`applied=false`、detail 声明 mihomo 不执行 globalScript；
  - `diagnostics`：23705 字节，顶层键含 `app/capabilities/state/runState/systemProxy/tun/helper/logs/transactions` 等，不含 `raw`；抽查导出包 `Bearer`/`password`/`secret` 只出现在 `redaction` 说明文字中，URL 路径已替换为 `/<redacted>`，无订阅 URL/凭据/邮箱实值；
  - `export-diagnostics`：成功写出 `data_dir/diagnostics/diag-20261227-013401-34226.json`（24041 字节）与 `diag-20261227-013501-36022.json`（25892 字节），文件 0600、目录 0700，`redacted=true`；
  - `helper-integrity`（修复后）：`installed=true`、`version=null`、`upgradeRequired=true`、`helperSecure=true`、`sudoersRuleOk=false`；检测到 `/Library/PrivilegedHelperTools/com.guoyuan.vueclashmimo.helper`（v1，1308 字节，root:wheel 0755）存在，root 内核副本不存在（`kernelHashMatch=false`），`/etc/sudoers.d/vueclashmimo`（90 字节，root:wheel 0440）不满足 v4 最小权限（应为 start/stop/status 三条精确命令），导致 `sudo -n helper status` 读不到版本；首次开启 TUN 时 `ensure_tun_helper` 需管理员权限重装/校验 v4 与内核副本（本次因互斥拒绝未到该步）。
- 真机验收发现并修复的缺陷：
  1. `diagnostics.rs::helper_integrity_report` 的 `flag(v,k,want)` 字段语义用反（`installed` 误用 `exists==false`、`helperSecure`/`clean` 反转）：真机上助手文件明明存在却报 `installed:false`+「未安装」。已抽纯函数 `helper_integrity_flags` 修正（`exists/isFile/rootOwned` 为 true 好，`isSymlink/*Writable` 为 true 坏），并区分「无法通过当前 sudoers 读取版本」原因；补 Rust 单测 `helper_integrity_flags_match_real_field_semantics`；真机复跑确认 `installed:true`、`upgradeRequired:true`、原因含 sudoers 非最小权限。
  2. `tx.rs::recover_pending_transactions_at` 在临时路径（单测）仍调用 `push_log` 写真实 `data_dir/logs/{core,error}.log`，导致 `cargo test` 把「unknown-op 未完成事务恢复失败」写进用户真实 error.log（真机 error.log 中 12-26 17:12–17:35 多条即由此产生）。已改为仅 `path == tx_file()` 才写盘日志；全量 `cargo test` 前后 error.log 29 行、core.log 65 行不变（验证通过）。
- 验证：`cargo test --offline` **51/51 通过 + 1 ignored（0 warning）**；真机 ignored 用例 `real_machine_acceptance_other_proxy_occupancy_is_guarded` 真机通过（11s）；`node --test tests/*.test.mjs` **61 项 / 60 通过 / 0 失败 / 1 跳过**（无 node_modules）。边界：本环境桌面操控缺辅助功能/屏幕录制权限，未做 GUI 点击验证（仅后端 `dispatch` 真机调用 + .app 真机启动/退出）；关闭 Clash Verge 后的系统代理/TUN 真实接管成功路径与 24/48/72h 长测未做。

## 2026-12-27 安全项3：内核下载无 SHA256 校验、geo 用 latest（已修复）

- 问题：`scripts/fetch-core.mjs` 下载 mihomo 内核不验哈希，geo 用滚动 `latest` 标签且不验哈希，已有文件只要非空就跳过；下载被篡改/损坏或本地文件被替换都无法发现，内核以 root 运行时风险放大。
- 修复：mihomo 固定 v1.19.35 + 固定 SHA256（.gz 哈希取 GitHub 官方 Release 资产 digest `82964a173f0c8741e22cf361dd9b78da1e8840c02ec0a1af6b5aa849a684aed7`，解压后哈希 `059cdc6ea7b10b4fdbf61be6541160a833a095f53ba1618aec3363a8c37c0f05` 由已验真 .gz 解压计算）；geo 固定 meta-rules-dat release 分支 commit `401afc32425fd96507007ce5ec3fd440a4566535`（2026-12-26，该仓库无版本标签），geoip.dat `ee2eef2e340ee28729eb2a81929e20fc4662a98151f893f1a04bf4b275606ffc`、geosite.dat `5a67d1b24133ff2ca10a90297c80f4bc57cbb0d8363efe05b22a361f355011fd`（官方 Release digest，本地按 commit 下载实测一致）。
- 行为：下载哈希不符拒绝且不落盘；已有文件复检哈希，不符删后重下；临时文件写入后改名，避免半成品。
- 验证：新增 `tests/fetch-core.test.mjs` 9 项，VM `node --test` 9/9；真实下载三件套端到端校验通过，二次运行全部跳过。未在 Mac 真机打包验证（下次 pack 时旧 geo 会被删后重下固定版本）。

## 2026-12-27 安全审计修复 1+2+4
- 项1 controller secret 明文下发界面：`get-kernel-config` 原样输出 infra 配置（含 secret），热更新界面可拿到控制口密钥。修复：下发前删 `secret` 字段，globalMerge/override 合并时也先剔除危险键。
- 项2 globalMerge 绕过黑名单：原只拦 mixed-port/external-controller/secret/tun 四键，可写 proxy-providers/rule-providers/external-ui/listeners 让 root 内核拉外部文件/开监听。修复：与 save-kernel-config 共用 `FORBIDDEN_CONFIG_KEYS`，保存时递归检查（键名小写+下划线归一），build_config 应用已保存内容前剔除顶层危险键、listeners 一律移除；save-kernel-config 嵌套危险键同样拒绝。
- 项4 订阅 http/SSRF/token 进日志：原允许 http、reqwest 自动跟重定向、错误信息含完整 URL。修复：强制 https；`validate_subscription_url` 查 localhost/.local/.internal、IP 字面量与 DNS 解析结果（私网/回环/链路本地/CGNAT/文档/保留段拒绝，任一解析结果非公网即拒绝），公网 IP 用 resolve_to_addrs 钉住；重定向改手动（Policy::none，最多 5 跳，每跳重校验，http 降级拒绝）；错误用 without_url 且只带域名。
- 残余风险：TUN fake-ip 模式下系统解析只给 198.18/19 假地址，先用国内 DNS 直查真实 A 校验+钉住；查不到（DNS 被 TUN 劫持）时放行给内核按域名拨号，真实 IP 未校验，恶意域名解析到内网仍可能被内核拨通。另：VM 无 cargo，未跑 cargo check/test 与完整 node 套件，只跑了新增断言的独立脚本；需在 Mac 上补跑 `npm test` 与 `cargo test`。

## 2026-12-27 安全项5：无签名热更新界面可调全部 IPC（已修复，分级白名单）

- 问题：热更新界面（`http://127.0.0.1:46619`，数据目录 `renderer-dist`，无签名）经 capabilities remote 放行后与打包界面共用 `bridge` 命令，可调全部 54 通道：读剪贴板、拿订阅 URL/原文、开 TUN、改设置、控制内核/系统代理。谁能写数据目录或抢占 46619，谁就能以界面身份执行敏感操作。
- 修复：`bridge.rs` 入口新增分级授权——Tauri 注入调用方 `WebviewWindow`，以窗口当前 URL origin 判来源（`ipc.rs::caller_tier`）：打包界面（`tauri://localhost`/`https://tauri.localhost`，debug 含 devUrl 5173）全放行；热更新 origin 与未知来源/URL 读不到（fail-closed）只许 `REMOTE_ALLOWED_CHANNELS` 17 个只读/低风险通道（client-error、diagnostics、global-script-status、helper-integrity、hide-window、logs、network-info、proxies、proxy-info、proxy-leftovers、read-traffic-log、rules-info、state、traffic-log-size、tx-status、version、wifi-info），其余 37 个敏感通道返回 `FORBIDDEN:` 并写 error.log，不进 dispatch。`hot_update.rs` 注释/启动日志与 `capabilities/default.json` 说明同步写清受限；remote 仍只放行 46619。未改 ipc_dispatch/config/fetch-core/Shared 锁。
- 行为变化：热更新界面只读查看，敏感操作须用打包界面（删数据目录 renderer-dist 后重启）。这是无签名热更新的既定取舍；签名校验未做，属后续项。
- 验证：ipc.rs 新增单测（origin 分级、白名单与通道表分区 17+37=54、敏感逐项拒绝/打包放行、FORBIDDEN 错误码），VM 独立 crate cargo test debug+release 3/3；unit.test.mjs 新增契约测试。VM 缺 gdk-3.0 整包 cargo check 不可行，API 签名按 tauri 2.13.1 源码核对；Mac 补跑 cargo test + 真机点测（热更新界面开关报 FORBIDDEN、打包界面正常）待做。
- 剩余风险：白名单只读数据仍可被恶意热更新界面读走（state/diagnostics 已脱敏，logs 含连接域名、network/proxy-info 含 IP/SSID）；remote origin 仍有 `core:default`（Tauri core 权限，非 app 通道）；proxy-info 内部会 ensure_core 拉起常驻内核（无配置变更）。彻底解决需热更新签名。

## 2026-12-27 测试变量修复
- tests/unit.test.mjs engineering baseline 测试中 app.rs 变量名为 rust，端口断言误写 rs 导致 ReferenceError；已改三行 rs→rust。备份 tests/unit.test.mjs.bak-20261227-rs。node --check 通过；完整 npm test 需 Mac 本地跑。

## 2026-12-27 P1/P2 骨架补齐（未真机验证）
- 改动：RunState verdict 裁决出口、配置权威字段回填、设置 effects 表、订阅自动更新循环+用量字段、连接页（connections/close-connection 两通道）、日志 log-batch 批量推送、format.js 抽分。备份 `.backup-20261227-p1p2/`。
- 已知取舍/风险：① globalMerge 改 dns/sniffer/mode/log-level 等权威字段生成时被回填、不生效（hosts 等保留）；② 旧订阅无 updatedAt 时启动约 1 分钟后自动补更新一次；③ 日志推送只覆盖应用日志，内核 stdout 行仍靠轮询，推送与轮询之间可能短暂重复显示（轮询校准后消失）；④ effects 按提交值与旧值比较，非法 logLevel 等校验失败时可能多触发一次无害热重载；⑤ 连接页关闭连接只许打包界面，热更新界面点关闭会报 FORBIDDEN。
- 未验证（VM 无 cargo、不能操作 Mac 终端）：完整 npm test、cargo test/check、打包、真机点测（连接页真实连接、自动更新到点触发、日志推送、设置间隔保存、权威字段回填后内核 -t 校验）全部未跑。打包命令见汇报；打包前先 Cmd+Q 旧进程。

## 2026-12-27 热更新无签名 + 订阅 URL 明文落盘（已修复）+ 工程目录改名

- 问题一：热更新界面无签名，谁能写数据目录 `renderer-dist` 谁就能让应用加载任意界面（虽有 IPC 分级白名单，只读数据仍可读、界面可被仿冒）。修复：Ed25519 签名清单 `hot-manifest.json`/`hot-manifest.sig`，公钥内置 `security.rs`，私钥只在本机 `~/.clash-mimo-v1-hot-signing.pem`（项目外、签名脚本收紧 0600）；启动/轮询/逐请求验签+逐文件 SHA-256，签名不对拒绝加载并回打包界面（tauri://localhost / Windows https://tauri.localhost），签好后轮询自动恢复。`npm run build` 自动签名（--if-key），`npm run sign:hot` 手动签，`--init-key` 轮换（换公钥后须重新打包）。当前 renderer-dist 已签名 9 文件。IPC 分级白名单不变。
- 问题二：订阅 URL（含 token）明文存 `state.json`，文件被拷走/同步/备份即泄漏。修复：落盘统一变换（state_store::save_atomic，所有写路径覆盖）为 ChaCha20-Poly1305 密文 `urlEnc`，密钥数据目录 `state-key.bin`（0600、自动生成）；读盘解密回内存明文；旧明文首次启动自动迁移（主文件写回加密、旧主文件进 .bak 前先加密、已有 .bak 明文原地 scrub）；密钥丢失/密文被改时保留 urlEnc 并逐条报错、不删数据、不造空 URL；界面/诊断脱敏丢 urlEnc。残余风险：同用户进程可同时读密钥与 state.json，非本机隔离；丢 state-key.bin 则订阅链接不可恢复（节点 raw 仍可用），备份须带密钥文件。
- 工程目录改名：`~/Desktop/VueClashMimoGPT` → `~/Desktop/ClashMimoV1`（目标不存在已确认）；README 当前口径与打包命令同步 `cd ~/Desktop/ClashMimoV1`、产物 `ClashMimoV1.app`；数据目录 `VueClashMimoV1` 与 identifier `com.guoyuan.vueclashmimo.gptv1` 不变。历史条目中的旧路径保留原样。
- 顺带修复：`runstate.rs` snapshot_with 引用不存在的 core_pid（现存编译错误，cargo check 实测），改按 core_running 判 mode。
- 备份：各改动文件 `.bak-20261227-hotsec`。验证：security 单测 4/4、state_store 新增 2 项、Node 契约 tests/security.test.mjs 3/3、Node 签→Rust 验跨语言通过、cargo check aarch64-apple-darwin --all-targets 通过（6 原有警告）。未打包/未真机：打包后验签名热更新、篡改回打包界面、state.json 只有 urlEnc 且刷新订阅正常、私钥文件权限 0600。

## 2026-12-27 退出清理没跑
根源：macOS 点 X 只 prevent_close+hide，不触发 ExitRequested，cleanup 不跑、日志无记录、内核后台常驻。修复：CloseRequested 与 ExitRequested 同路 cleanup 后 exit(0)，Exit 兜底，事件直写日志。Node 测试 91 项 90 过 1 跳过 0 失败；未打包真机验证。

## 2026-12-27 开关独立无延迟 + TUN 助手安装日志（VM 修复，19:52 同步 Mac，未打包真机验证）
- 开关要点 2-3 次根源：前端系统代理/TUN 共用 busy，一个处理中另一个点击被忽略；后端全局写锁 try_lock，第二个开关被拒绝回滚；3 秒刷新覆盖乐观状态；系统代理打开同步等真流量验证（最长 8 秒×多轮）；并行回滚误伤另一个开关。修复：前端拆 proxyBusy/tunBusy 与 proxyDesired/tunDesired，后端拆 PROXY_SWITCH_LOCK/TUN_SWITCH_LOCK 可并行、同开关连点以最后一次为准，系统代理先写并回读确认立即生效、真流量验证异步，取消全局 previous_state 回滚，proxy_busy 改计数器，TUN 关闭轮询 150ms→100ms。
- TUN 助手安装失败日志为空根源：osascript 报错与用户取消 -128 全在 stderr，run_cmd_interactive 只取 stdout。修复：失败带退出码+stderr+stdout，区分「管理员授权被取消」与安装脚本具体失败，授权前记日志，密码框加说明 prompt，sudoers secure_path 引号修正；先装助手成功后才写 TUN 意愿，失败不改状态、不重载普通内核、不动系统代理。用户已决定用助手安装：首次开 TUN 输一次管理员密码，装好后开/关零密码。
- 同步：Mac 离线期间修复在 VM 副本，19:52 同步 12 文件（src/App.vue、src/components/HomePage.vue、src/components/SettingsPage.vue、src-tauri/src/app.rs、src-tauri/src/app_parts/ipc_dispatch.rs、core_tun.rs、base.rs、proxy_system.rs、src-tauri/src/system_command.rs、tests/unit.test.mjs、tests/fault-isolation.test.mjs、README.md），Mac 原文件备份 `.bak-20261227-switchsync`。验证：Node 全量 92 项 91 过 1 跳过 0 失败（VM）；Rust 编译/打包/真机未验，待 Mac 打包后验开关一次生效、首次 TUN 输密码装助手后零密码。

## 2026-12-27 打开黄色「正在读取应用状态」提示去掉（已同步 Mac，未打包真机验证）
- 根源：App.vue 状态横幅 `state-health-banner` 在 stateHealth!=='ready' 时显示，loading 阶段即出黄色条。修复：横幅只在 stateHealth==='error' 时显示（保留失败原因+重新读取按钮），loading 不再显示任何提示。备份 App.vue/unit.test.mjs `.bak-20261227-noloadingbanner`。验证：Node 全量 93 项 92 过 1 跳过 0 失败（VM，新增回归断言）；Mac App.vue 回读与 VM 一致。打包后验打开无黄色条。

## 2026-12-31 01:40 清理临时快照与备份（#cleanup #snapshot #tmp）

- 背景：v1.0.3 发布后收尾，按用户要求「快照 tmp 全部 delete」。
- 删除清单：工程内 `*.bak-*`（改前备份，89 个文件）与 `.backup-20261227-optimize/`、`.backup-20261227-p1p2/`、`.backup-20261227-terminal/` 共 121 项（含 30 个被 git 跟踪的 `.bak-*` + 62 个被跟踪的 `.backup-*` 内文件）；`~/proxy.bak-20261229-before-port-guard`、`~/proxy.bak-20261230-before-netroute` 2 份。
- 保留：`.gitignore` 中 `*.bak-*` / `.backup-*/` 规则（单测断言引用）；应用运行数据目录的滚动备份 `state.json.bak` / `config.yaml.bak`（程序自用，非测试快照）；根目录已发布过的 v1.0.2 本地 zip（`ClashMimoV1.app.zip`，Release 资产另有存档，暂未删）。
- 核对：删除后工程内匹配 0 项、`/tmp` 相关残留 0 项；`node --test tests/*.test.mjs` 93 pass / 0 fail；功能代码未改动，桌面 `ClashMimoV1.app`（v1.0.3）与发布包不变。
