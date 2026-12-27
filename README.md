## 2026-12-27 TUN 设置（参考 ClashVerge 参数）
- 设置页新增「TUN 设置」：堆栈 System/gVisor/Mixed/MIPS（默认 Mixed）、DNS 模式 Auto/Disabled/Native/Hijack（默认 Hijack）、虚拟网卡名称自定义（默认 utun）、自动设置全局路由开、严格路由关、自动选择流量出口接口开、DNS 劫持 any:53、MTU 1500。
- 保存走 settings 通道逐项白名单校验（网卡名/MTU 576–9000/DNS 劫持 host:port），非法报错不保存；保存后热重载内核配置。
- 配置生成 infra_config 读 state.tunSettings，非法值回落默认。DNS 模式映射：Hijack/Auto 劫持 any:53，Native 不劫持，Disabled 关内核 DNS 且不劫持。
- 备份：各文件 .bak-20261227-tunsettings。测试新增 TUN 参数断言。未真机验证：MIPS 堆栈内核是否支持、改参数后 TUN 实际接管。

# VueClashMimo V1 使用说明

2026-12-27：系统代理关闭慢修复，三协议 networksetup 并行读/并行关；TUN v4 助手已装后沿用已装 root 内核，不因哈希不同重复弹管理员密码。首次开启 TUN 仍需输一次密码安装 gptv1 助手（本机尚未装，只有旧 V2 助手），安装后零密码。需重新打包。

2026-12-27：TUN 乐观更新后测试断言同步，tests/unit.test.mjs 由 call('tun', !tun.value) 改为 call('tun', !prev)；备份 tests/unit.test.mjs.bak-20261227-tunprev。

2026-12-27：系统代理/TUN 开关乐观更新，点击立即动画，后端异步确认，失败回滚红字；需重新打包生效（热更新界面只读）。

2026-12-27：Shared 拆锁编译错误 7 处已修（log_and_threads/hot_update 去 &bool、node_switch/app 赋值去 &、traffic 双重可变借用改局部 traffic_dirty 标志后回写）；备份 *.bak-20261227-sharedfix。完整 cargo test 需 Mac 重跑打包命令验证。

## 2026-12-27 继续优化（当前口径，以此为准）

- 当前身份：应用名 `VueClashMimoV1`，品牌 `ClashMimoV1`，版本 `1.0.0`，identifier `com.guoyuan.vueclashmimo.gptv1`。工程目录仍为 `~/Desktop/VueClashMimoGPT`（目录名不等于应用名）。
- 数据目录 `~/Library/Application Support/VueClashMimoV1/`，日志在其 `logs/`；端口混合 47617、控制 19092、DNS 1055、查 IP 47618–47637、热更新 47638、单实例 47639；fake-ip 198.20.0.1/16。
- 打包只打 .app（不打 DMG）：先 Cmd+Q 退出旧版，再跑下方命令。`npm run pack` 会连 DMG 一起打，不要用它做日常打包。
- 热更新界面只读：敏感通道只许打包界面，热更新界面点开关报 FORBIDDEN 属预期；删除数据目录 `renderer-dist` 后重启回打包界面。
- globalScript：mihomo 内核不执行，界面入口已删除；旧保存文本保留在状态里不生效、不写入内核配置。
- CSP 已启用（tauri.conf.json）：只放行自身、热更新 127.0.0.1:47638、开发 localhost:5174、检查更新 api.github.com；object-src none。
- LICENSE：MIT（本应用代码）；mihomo 内核与 geo 数据为第三方组件，按其各自许可。
- 内存证据：打包后运行 `bash scripts/measure-memory.sh` 测 App+内核 RSS 合计；未测前不宣称低于 100MB。
- Shared 单锁已拆四把领域锁（data/runtime/stats/ui，锁序固定，跨域全锁、单域热路径只锁一域）；需打包后真机验证。
- 未完成：真机 GUI 点击、关闭 Clash Verge 后成功接管、TUN 助手升级、24–72h 长测、GitHub 提交、签名公证。下方历史记录中的 V2 名称/端口/目录为旧记录，不代表当前身份。

打包命令（.app only）：

```bash
cd ~/Desktop/VueClashMimoGPT && node scripts/fetch-core.mjs && npm test && cargo test --manifest-path src-tauri/Cargo.toml && npm run tauri -- build --bundles app && cp -R src-tauri/target/release/bundle/macos/VueClashMimoV1.app ~/Desktop/ && touch ~/Desktop/VueClashMimoV1.app && open ~/Desktop/VueClashMimoV1.app
```

---

2026-12-27：启动页修复，src/main.js mount 成功后隐藏 #startup-fallback，自检失败/启动失败才显示；热更新已同步数据目录 renderer-dist（assets 先、index.html 后），需 Cmd+Q 重启 App 验证。is_public_ip 同步拦截本版 fake-ip 198.20.0.0/16（非公网，订阅 SSRF 拦截）；单实例握手测试标签对齐源码 ClashMimoGPTV1。fake-ip 为 198.20.0.1/16，单元测试断言已同步。state_persist.rs 括号残留已修复。probe_network.rs 端口方法与 ValidatedSubUrl 脱敏 Debug 已修复。

## 2026-12-27 身份隔离（当前身份，以此为准）

- 应用名 `VueClashMimoV1`，品牌 `ClashMimoV1`，版本 `1.0.0`。
- identifier `com.guoyuan.vueclashmimo.gptv1`，与现有 V1/V2 不同。
- 数据目录 `~/Library/Application Support/VueClashMimoV1/`，日志在其 `logs/` 下；不读取、不迁移现有 V1/V2 数据，首次启动空订阅。
- 端口：混合 47617、控制 19092、DNS 1055、查 IP 47618–47637、热更新 47638、单实例 47639；fake-ip 198.20.0.1/16。与现有 V1（44617/19090/1053）、V2（45617/19091/1054/46619/46620）、Clash Verge（7897）不冲突。
- TUN 助手、sudoers、开机自启、终端注入标记、localStorage 键均使用 gptv1 独立命名。
- 下方历史记录中的 V2 名称、端口和目录是旧记录，不代表当前运行身份。
- 未打包，等待用户确认后再打包验证。

---

Tauri 2 + Rust + Vue 3 重做版。界面与 Electron 版（VueClashMimo）完全一致，功能逐项保留，
后端从 Node/Electron 换成 Rust，不再内置 Chromium，内存占用大幅降低。

## 为什么做 V2

- Electron 版运行时约 336MB（主进程 57 + 界面 94 + GPU 134 + Helper 13 + 内核 38）。
- Tauri 用系统 WebView（macOS WKWebView），不打包浏览器；Rust 后端只占几十 MB。
- 内核仍是 mihomo v1.19.35（Go），代理协议/规则/DNS 行为不变。

## 功能（与 V1 一致）

- 六菜单：首页 / 节点 / 订阅 / 规则 / 日志 / 设置，左上角品牌 ClashMimo，猫图标。
- 多订阅共存、右键菜单、订阅分行卡片（来自/更新时间/已使用总量/到期时间）。
- 全球智能粘性切换：美国节点 ≤300ms 不动，>300ms/连不通才换（优先美国，美国全挂换香港），
  香港时美国 ≤200ms 才切回；手动选的节点永不自动动。
- 代理 IP 在切换节点/手动刷新时查（内核常驻时系统代理/TUN 关着也能经系统代理同一 mixed 端口查当前出口：规则/全局=所选节点，直连=本地出口），IPv4 + 城市/国家中英 + 服务商；查询失败原因显示在 IP 卡里（不弹框），15 秒后自动重试，不再一直空白。
- 下载流量统计：今日/昨日/本小时/内核累计，波形带速度刻度，每小时追加 traffic.log，
  凌晨汇总昨日全天；打开日志可修改保存（行号+高亮）。
- 系统代理与 Clash Verge 等其他代理软件互斥（无冲突确认弹框）：对方活着占用当前主用网络服务的系统代理（如 Wi-Fi 指向 127.0.0.1:7897）或对方 TUN 正在接管流量（IPv4/IPv6 路由 + 接口/进程归属判定，系统 VPN 不误判）时，点开本软件系统代理/TUN 直接拒绝并在开关下方显示原因（未改动任何设置、不弹框、不抢、不杀内核）。V2 开启/关闭只操作当前主用网络服务，并用 ProxyLease 记录自己实际写入的服务/端口/协议；关闭只释放租约里、当前仍指向本软件的项，绝不动 Clash Verge 的 7897，也不顺手清理其他网卡的旧配置（旧版残留去「设置 → 旧版代理残留诊断」只读扫描、确认后清理）。看门狗 5 秒只读主用服务：**严格只看不写 Wi-Fi 系统代理配置**（不调用 networksetup 写命令、不抢不清理，对方正在使用代理/监听端口时 Wi-Fi 设置保持原样），检测到外部占用只置 Yielded 让出（清终端环境、TUN 同步关闭、内核常驻不杀，内部租约留待用户手动开关时按“当前仍指向本软件才处理”）；**外部代理释放后只提示“外部代理已释放，V2 未自动恢复，请手动点击开启”，绝不自动恢复**，只有手动点击开启才重新做完整冲突检查。支持终端环境变量注入。
- TUN 临时接管学规则：期间记录 WhatsApp/Gemini 等应用访问的国外域名，自动写 PROCESS-NAME＋域名强制代理规则并生效；关 TUN 先学完最后一波连接，再热重载撤掉虚拟网卡/分流路由（内核常驻未杀、系统代理原样不动、学到的规则保留生效）。
- 延迟浅色配色、Timeout/>500ms 节点隐藏、手动全部测试临时显示。
- 点 X 收起动画后隐藏（内核常驻），点 Dock 恢复；打开 App 即启动内核，退出 App（Cmd+Q 或 SIGTERM/SIGINT）清理：关闭指向本软件的系统代理并停内核。
- 与 V1 完全分开：V2 独立数据目录 `~/Library/Application Support/VueClashMimoV2`，
  独立端口组（见下），页面控件/设置/节点选择/流量账本/日志/终端注入/开机自启互不影响，
  两版内核可同时运行。唯一保留：V2 首次启动时只从 V1 复制订阅（含 URL 与已下载节点），
  之后两版订阅各自独立、互不回写（V2 删订阅不会被 V1 复活）。
- 注意 macOS 系统代理只有一个、TUN 也只能一个：V2 与 Clash Verge/V1 互斥，不能同时打开；V2 开关期间被其他软件接管（对方端口活着或对方 TUN 接管）或关闭时，看门狗 5 秒内让出并置 Yielded，界面显示当前主用服务、系统代理归属（本软件/外部/未启用/未知）与 V2 状态（已关闭/启动中/已接管/已让出/失败），不抢回、不改对方设置、不杀内核；对方释放后 V2 保持已让出、提示手动开启，不会自动恢复。要用本软件请先关闭对方的系统代理/TUN，再手动点 V2 开关。TUN 与系统代理在 V2 内互不联动，内核常驻不因开关被杀。

## 开发与打包（Mac）

一条命令完成（没装 Rust 会自动装并在同一终端生效；先 Cmd+Q 完全退出旧版，不删桌面 App）：

```bash
command -v cargo >/dev/null || curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y; . "$HOME/.cargo/env"; cd ~/Desktop/VueClashMimoV2 && npm install && npm run pack && cp -R src-tauri/target/release/bundle/macos/*.app ~/Desktop/ && open ~/Desktop/VueClashMimoV2.app
```

- `npm run pack` = 下载内核/geo（已有跳过）+ `tauri build`（自动先构建前端）。
- 开发调试：`npm run tauri dev`。
- 单元测试：`cd src-tauri && cargo test`。

## 目录结构

- `src/App.vue` 界面（与 V1 同一份，仅桥接适配：日志读取/关闭动画/剪贴板读；系统代理与 TUN 两个开关均无确认弹框）。
- `src/main.js` Tauri 桥接：`window.api.invoke/on` → Rust `bridge(channel, arg)` 单命令分发。
- `src-tauri/src/app.rs` Rust 后端全部逻辑（订阅/配置生成/内核进程/系统代理/流量/测速）。
- `src-tauri/tauri.conf.json` 窗口 1120×740、最小 960×640、内核与 geo 作为 resources 打包。
- `core/` mihomo 内核 + geo 数据库（打包前自动下载，不进 git）。
- `scripts/fetch-core.mjs` 下载内核/geo。

## 端口

- V2：混合端口 45617，控制 19091，DNS 127.0.0.1:1054，查 IP 专用入口 45618–45637 探活，
  fake-ip 段 198.19.0.1/16。V1 是 44617/19090/1053/44618 起/198.18 段，两组不重叠；
  V2 设置里不许把混合端口改成 V1 或自己的控制/DNS/查IP端口。

## 变更记录

- 2026-12-27：`app.rs` 物理拆分到 `src-tauri/src/app_parts/` 13 个领域片段（`include!` 同模块展开，零行为变化，展开等同原文）；P0-001 锁范围继续收窄（`state`/`proxies`/`rules-info` 锁内只取快照，脱敏与静态解析移到锁外）；P1-002 增加 `@vue/compiler-sfc` devDependency 并重建 lock，干净 `npm ci` 后真实 Vue 渲染故障注入测试通过（Node 61/61、0 跳过）。验证：`cargo test --offline` 47/47（0 warning）、`node --test` 60/61（工程目录无依赖时 1 跳过）/ `npm ci` 后 61/61。按用户要求本版不做真机与 24–72h 长测。
- 2026-12-26（第五/六批，源码+本地单测，按用户要求不做真机/长测）：`stateRevision` 单调写入代次（提交/候选提交/后台落盘/回滚恢复四条路径，回滚取 max+1 不倒退）；特权助手命令 20 秒硬超时与 PID 复用保护；P1-001 请求级幂等（后端 requestId 在途拒绝/完成重放，前端超时重试复用同一 ID 自动对账，`bridge` 增加 `request_id` 参数）。验证：`cargo test --offline` 47/47（0 warning）、`node --test` 61 项 60 通过 1 跳过。剩余代码项：`Shared` 领域拆锁、`app.rs` 拆文件。
- 2026-12-26（第四批，源码+本地单测，未真机）：写命令全局互斥（`MUTATE_OP_LOCK`，重复点击立即冲突，读命令不占锁），修复 dispatch 失败回滚并发命令修改的隐患；后台落盘在保存锁内取最新内存快照（防旧快照覆盖并发提交）；补齐监督器重启、bridge panic 回滚、panic 诊断落盘、状态恢复失败、后台并发写盘 5 个 Rust 行为测试；前端 `ipc-client.js` 写通道超时明确「结果未知、刷新状态核对、不要立即重复提交」。验证：`cargo test --offline` 43/43（0 warning）、`node --test` 60 项 59 通过 1 跳过（缺 vue 依赖）。
- 2026-12-26：按 `docs/engineering/09_MASTER_REMEDIATION_BACKLOG.md` 完成前三批源码修复（均只做到源码 + 本地单测，未真机）：修复恢复包 `infra_config()` 截断导致无法编译；后台线程命名创建/失败回报/监督重启（release 改 `panic="unwind"`）；`lock_bg` 锁中毒恢复与 `dispatch` fail-closed；状态写盘移出 `Shared` 锁（`commit_state_guard`/`commit_candidate_state`/`persist_after_unlock`）；`run_cmd` 10 秒超时；`core/error` 日志 5MB 截断式轮转、`traffic.log` 32MB 上限、移除未监听的逐行 `log` 事件；`apply_selection`/自动切换回读确认与 `selectionSource=manual` 保护；panic 钩子写 `logs/panic.log`；IPC 参数校验与前端按通道超时；同 URL 订阅并发下载互斥。验证：`cargo test --offline` 37/37、`node --test` 58/58（1 skip，缺 vue 依赖）。剩余项与真机/长测边界见 09 清单与 08 审计报告。
- 2026-12-21：V2 首版。Electron 后端 1434 行 main.js 全量移植 Rust（app.rs 约 2900 行含测试），
  界面原样复用；traffic.log 改走 Rust 读写（WebView 不能 fetch file://），
  关闭动画由 Rust 拦截 close 事件通知界面播放后 hide，
  两个开关均无应用内确认框（TUN 直接开/关；系统代理打开被其他软件占用时直接拒绝并显示原因，不与对方抢），剪贴板读写走 pbcopy/pbpaste。
- 2026-12-21：修复真机首次打包编译失败（Arc 被 move 进窗口事件闭包后又在 run
  闭包使用，E0382），给 run 闭包单独 clone 一份 shared；清掉 4 个 warning。
  VM 已用 `cargo check --target aarch64-apple-darwin --all-targets` 复现并验证
  修复（exit=0、0 warning）；真机打包/内存仍待实测。
- 2026-12-21：V2 与 V1 分开（用户要求）：独立数据目录 VueClashMimoV2、独立端口组
  45617/19091/1054/45618起、独立终端注入标记与开机自启 label、界面 localStorage 键加 v2 前缀；
  首次启动只从 V1 复制订阅（含 URL），其他设置不搬。看门狗改为系统代理指向别的软件时不抢。
  VM 验证：cargo check --target aarch64-apple-darwin --all-targets 通过、前端 build 通过；
  真机打包/双开实测待确认。

## 2026-12-21 左上角品牌名
- 左上角改为 **ClashMimoV2**；图标+名字 div 限宽不超侧栏边框，窗口变窄时图标/字号同步缩小。改界面需重新打包才进 .app。
- 技术对比见 `~/workspace/your_files/V1-V2技术对比.md`。

## 2026-12-21 界面热更新（不用打包）
- V2 已实现与 V1 一样的界面热更新：Rust 后端起只绑 127.0.0.1:47638 的静态服务器，
  托管数据目录 `~/Library/Application Support/VueClashMimoV2/renderer-dist`，窗口加载该界面（不读桌面，启动不弹桌面权限框）；
  2 秒轮询 index.html 的 mtime+size，同步新构建后自动刷新（等 600ms 等 assets 齐）。
- 以后改界面（App.vue 等）：构建后把 renderer-dist 同步到数据目录 `~/Library/Application Support/VueClashMimoV2/renderer-dist/` 即可（同步到桌面源码目录不会热更新、App 也不会去读桌面），
  运行中的 V2 自动刷新，不用打包、不用重启。同步顺序：assets 先、index.html 最后。
- 数据目录 renderer-dist 不存在或 46619 起不来时，自动退回包内界面，日志页有说明。
- 只有 Rust 后端改动才需要打包；本次热更新机制本身在后端，需打包一次才生效，
  之后界面改动全部热更新。热更新端口 46619 已加入混合端口禁用名单。
- IPC 权限：capabilities/default.json 的 remote urls 只放行 http://127.0.0.1:47638；
  静态服务器校验 Host、拒绝路径穿越，只服务 renderer-dist 目录内文件。

## 2026-12-21 ACL 闪烁修复 + error.log
- 热更新 origin 127.0.0.1:47638 是远程 origin，自定义命令 bridge 必须在 build.rs
  用 AppManifest 声明、capability 放行 allow-bridge，否则 `Command bridge not allowed by ACL`、
  所有 IPC 被拒、首页轮询重试闪烁。本次是后端改动，需打包一次，之后界面继续热更新。
- 错误统一追加写 `~/Library/Application Support/VueClashMimoV2/logs/error.log`
  （后端 error 日志 + 通道失败 + 界面回传错误，同错 60 秒去重，只追加不覆盖）；
  日志页顶部显示该路径。排查先看 error.log，再看 core.log（内核全量日志）。
- 防闪：错误红字成功才清、同错不重复赋值；refresh 失败退避到上限 15 秒；
  热更新按 index.html 内容哈希判变化，touch 不重载。
- 三版技术对比（V1/V2/Clash Verge，源码/UI/网络/内存/IO/线程逐项）：
  `~/workspace/your_files/V1-V2-ClashVerge技术对比.md`。

## V1/V2 分开（2026-12-21）
V2 独立：工程 ~/Desktop/VueClashMimoV2、数据 ~/Library/Application Support/VueClashMimoV2/、日志 logs/{core,error,traffic}.log、端口 45617/19091/1054/热更新46619。内核常驻（有订阅就起，关代理/TUN不杀，退出/删光订阅才停，约38MB换稳定）。错误不弹红框，只写 error.log。首次启动仅复制 V1 订阅 URL 并自己下载，其余互不共享。

## 版本号 / 检查更新 / DMG（2026-12-21）
- 当前版本 v2.0.0，唯一来源 `package.json` 的 `version`，与 `src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json` 三处必须一致；界面显示版本号。
- 「检查更新」手动触发：查 GitHub 仓库 `guoyuan96/VueClashMimoV2` 的 Releases 最新版并比对版本号；有新版显示「打开下载」下 DMG 手动安装。仓库私有/未发 Release 时接口 404，界面如实提示未找到公开版本，不假装最新。不自动下载安装（未签名自动更新会被 Gatekeeper 拦）。
- DMG：Tauri bundle targets 已含 app+dmg，`npm run pack` 在 `src-tauri/target/release/bundle/dmg/` 生成 DMG。
- 发版流程：改代码 → `npm test` 全过 → 升版本号 → 打包真机验证 → 推 GitHub → 打 tag 发 Release 并上传 DMG。

## 2026-12-21 启动自检 + 渲染测试 + 全局错误弹框
- `npm run test:render`：先 `npm run build`，再借同目录 `../proxy-app`（找不到依次 CameraTool/DJIMicTool/QzoneTool，或 `$ELECTRON_BIN`）的 Electron 真加载 `renderer-dist/index.html` 真挂载 Vue，断言 DOM 含 ClashMimoV2/系统代理/当前节点、启动自检 ok、无 ReferenceError 类致命控制台错误、无全局错误弹框。V2 自身是 Tauri、不新增 Electron 依赖；借 Electron 加载时无 Tauri bridge，bridge 业务错误容忍（只计数），界面照常渲染不空白才算过。Linux 无桌面时自动用 xvfb-run。改界面交付前固定跑 `npm test` + `npm run test:render`，build 过不等于界面能打开。
- 启动自检（src/main.js）：mount 后下一帧查 #app 是否真有内容且含 ClashMimoV2，结果挂 `window.__CLASHMIMO_V2_SELF_CHECK__`；空白判定为全局错误。
- 全局错误弹框：mount try/catch、Vue `app.config.errorHandler`、window error/unhandledrejection、启动自检失败 → DOM 弹框显示真错误（可关闭、同错 60 秒只弹一次）+ 回传 client-error 追加写 error.log。业务错误（bridge 通道失败、订阅/内核/代理 IP 等）仍只写 error.log、不弹框、不恢复首页红错误框。
- 本次只改界面（src/main.js）+ 测试脚本 + package.json 的 test:render，Rust 未改：已装的 V2 靠热更新同步 renderer-dist 即可；但此前空白修复本身还需用户重新打包一次（包内旧界面仍是空白版），打包后后续界面改动继续热更新。

## 2026-12-21 节点隐藏规则纠正 + 单实例锁
- 节点隐藏条件：只有系统代理/TUN 开启、且本轮测速后，Timeout / >500ms 慢节点才隐藏；
  代理/TUN 关闭时全部节点显示不隐藏（哪怕历史测过 Timeout 或慢）。开代理/TUN 后自动测全部节点，测完才隐藏。
- 节点页显示已隐藏数（搜索行全页合计 + 每组分组头：已隐藏 X 个（Timeout A · >500ms B），
  可用+Timeout+慢=总数对得上）；全被隐藏时显示原因和恢复办法，不再订阅有节点、节点页一片空白。
- 内核未起/端口冲突测速失败不记 Timeout：后端先查混合/控制/DNS 端口占用并报明冲突端口，
  测速传输失败/内核无响应直接报真实错误写 error.log，失败节点不进结果表，
  界面不写 delay、不记 Timeout 计数、不隐藏；只有内核明确回测速失败才算真 Timeout。
- 单实例锁：离线 Cargo 缓存里没有 tauri-plugin-single-instance，用 std 等价实现不新增依赖——
  主实例绑 127.0.0.1:46620 监听聚焦请求，第二次启动握手后聚焦已有窗口并退出，
  不建第二个窗口/内核抢端口；46620 被无关软件占用且握手对不上时写 error.log 后无锁继续启动。
  46620 已加入混合端口禁用名单。V1/V2 订阅 URL 相同不变。
- 本次改了 Rust 后端（单实例/测速分类/端口预检），需重新打包一次才进已装 App；界面部分热更新。
  不打包 DMG（按本次要求）。

- 2026-12-21：修复内核运行后节点页变空——chunked 响应改为按字节解码（中文节点名不再错位），`/proxies` 回包异常时记 error.log 并回静态节点兜底，界面不清空已有分组。需打包一次生效。

- 2026-12-21 V1 数据目录统一为 `~/Library/Application Support/VueClashMimo/state.json`（单层）后，V2 首次启动种子读取先查各旧名直接 state.json、再兜底旧双层 `<旧名>/proxy-app/state.json`，仍只复制订阅 URL。Rust 改动需打包一次；本机无 cargo，未跑 cargo check，真机打包验证。

## 日志说明（2026-12-21）
- 日志页默认最新在上，按钮可切最旧在上。
- core.log：内核全级别（debug/info/警告/错误）混在一起；error.log：只记错误，找错误看这个；traffic.log：流量，每小时整点追加上一小时，所以文件时间滞后，界面显示已记到几点、下次几点追加。
- V1 日志目录 ~/Library/Application Support/VueClashMimo/logs/，V2 为 VueClashMimoV2/logs/，分开不共用。

- 开代理失败处理：先起内核、成功才写系统代理；内核启动瞬时失败自动重试一次，端口被占直接报冲突；任何一步失败回滚系统代理并在开关下方显示原因，详情记 error.log，不会留系统代理指向没在跑的内核。

// 2026-12-21 全量审计优化：P0 闲置轮询不再拉起内核（仅代理/TUN开时自愈）、测速/接管失败界面可见、UUID安全切片、系统代理缓存5s。

- 2026-12-21 GitHub 完整入库：二进制资产（brand-v2.png, src/cat.png, src-tauri/icons/32x32.png, src-tauri/icons/64x64.png, src-tauri/icons/128x128.png, src-tauri/icons/128x128@2x.png, src-tauri/icons/icon.png, src-tauri/icons/icon.icns, src-tauri/icons/icon.ico）以 base64 文本存 `assets/*.b64`，`node scripts/restore-assets.mjs` 还原并校验 sha256；`npm run pack` 自动先还原。fresh clone 可直接打包。

- 两个开关均无确认弹框：点 TUN 后 core.log 出现「TUN 开关请求：开启」，正常时热重载后出现「TUN 已接管数据包：虚拟网卡 utunN 已创建…」，被 Clash Verge 占用时出现「开启 TUN 已拒绝：TUN 未开启：其他代理软件正在使用系统代理…」并在开关下方显示；点系统代理正常时出现「接管前验证：…真通」，被占用出现「打开系统代理已拒绝：系统代理未打开：其他代理软件正在使用系统代理…」。首次安装特权助手仍需输一次系统管理员密码（系统框），之后零密码。Clash Verge 占 7897 时本软件不抢、直接拒绝并保持原样；Verge 启用/退出接管时看门狗 5 秒内同步让出并记「检测到其他代理软件占用…本软件互斥让出」。

- 2026-12-21 TUN 提权启动不用 nohup（无终端会退出），改 perl setsid 脱离会话；内核启动互斥，防轮询与 TUN 通道并发双启动。

- 2026-12-21 窗口紧凑：默认 980×660、最小 880×600，侧栏176px，菜单16px/44px，首页卡片收紧，结构不变。界面热更新，窗口默认尺寸需打包生效。

- 2026-12-21 首页代理 IP 卡与内核卡上下边框对齐：两卡同放首页网格第 3 行，节点卡跨 1-2 行，宽窗下顶/底边严格同线。

- 2026-12-21 TUN 特权助手（对标 Clash Verge 的 LaunchDaemon helper）：首次开启 TUN 输一次管理员密码，把助手装到 `/Library/PrivilegedHelperTools/com.guoyuan.vueclashmimo.helper` 并写 `/etc/sudoers.d/vueclashmimo` 免密规则（visudo 校验）；之后 TUN 开/关都走助手，不再弹密码。助手只接受 start/stop/status，严格校验 mihomo 内核文件名与本应用配置/日志目录。卸载助手：`sudo rm /Library/PrivilegedHelperTools/com.guoyuan.vueclashmimo.helper /etc/sudoers.d/vueclashmimo`。

- 2026-12-21 TUN 残留内核端口冲突：关 TUN 后 root 内核异步退出、端口未释放就恢复系统代理起新内核，会报 45617/19091/1054 端口冲突。修复：stop 等端口真正释放（最多 5 秒）才返回；起内核遇端口被占先自动回收自己的残留内核（特权助手免密 stop，或 lsof 核实为本应用 mihomo 才 kill），回收成功继续启动，不再让用户 Cmd+Q 猜。

- TUN：特权助手已安装后开/关零密码（同Clash Verge装助手一次）；启动后日志验证「TUN 已接管数据包：虚拟网卡 utunX，默认路由走 utunX」才算真接管（验证地址 198.19.0.1，跟 V2 fake-ip 段一致，不是 198.18.0.1）。
- TUN关闭自动恢复系统代理时，内核启动互斥的等待者会接手启动，不再误报“内核正在启动中”。
- 2026-12-21 TUN 对标 Clash Verge 源码（feat/proxy.rs toggle_tun_mode 只 patch enable_tun_mode，feat/effects.rs Tun=>ClashConfig 热重载，core/service.rs 特权服务常驻 root 内核）：V2 root 内核常驻后，TUN 开/关只写配置+PUT /configs 热重载，不杀内核、不撞端口、系统代理不断；只有普通内核首次开 TUN 才换 root 内核一次。

- 2026-12-21 抄 Clash Verge 实现优势（分析文档6条）：①RunState 状态机单一事实源（src-tauri/src/runstate.rs，模式/代理意愿/TUN/启停互斥/代次只记一处，state 接口带 runState）；②配置事务（config_tx.rs：生成→mihomo -t 校验→原子落盘备份 .bak→热重载→失败回滚旧配置，指纹缓存不重跑校验）；③内核常驻（启动即起、关代理/TUN/测速/让出都不杀、轮询自愈，退出或删光订阅才停）；④拆模块（后端 runstate/config_tx/ipc，前端六页+ConfirmDialog 组件）；⑤IPC 类型化（ipc.rs：44 通道表、bool/string 类型化参数、稳定错误码进 error.log）；⑥真机点测清单 docs/真机点测清单.md。单测 29/29、cargo check aarch64 零警告、build/render PASS；Rust 需打包真机验证。

- 2026-12-21 规则页接线：加规则输入框+添加/恢复已删按钮、每行删除按钮（后端通道早有、界面未挂入口，点测清单核对时发现）。界面热更新。

- 2026-12-22 接管前验证：开系统代理先 https 测速验当前节点真通，不通换活节点，无活节点不接管、保留原代理设置；测速 URL 改 https（http 被供应商劫持假活）；真实 dial 超时强制换节点。

- TUN 端口回收：19091 TIME_WAIT 不误判占用（连接探测），残留内核多轮回收自动恢复不报错。
- 2026-12-22 CV TUN逐行对照修复：特权助手已装后内核恒以管理员权限常驻（同CV Service Ready恒Service），TUN开/关只热重载配置、永不换内核，残留端口冲突不再产生；助手脚本v2可认领/停止pidfile丢失的本应用mihomo残留（新装助手生效，已装旧助手不强制重装、不弹密码）。Rust改动需打包真机验证。

- 2026-12-22 三者独立（对标 Clash Verge feat/proxy.rs+effects.rs）：内核打开软件就启动、退出才停（无订阅以直连空配置常驻，删光订阅只热重载）；系统代理开关只写 OS 指向；TUN 开关只改 tun.enable 热重载。开/关 TUN 绝不自动打开/关闭系统代理，关系统代理/TUN 都不杀内核。

- 2026-12-22 TUN 开关失败隔离 + 打开/关闭点测：TUN 启动验证失败只回滚 tun 配置并返回错误，不再停内核/不动系统代理（已开的系统代理不会指向死端口断网）；关 TUN 需轮询确认 utun/分流路由 3 秒内撤掉才算成功；TUN 失败不触发 ensure_core 自动重试。真机新包点测：启动内核常驻、TUN 开/关全程无弹框、utun7+分流路由出现/撤销、系统代理开/关均正常、直连和经 45617 均 204。

- 2026-12-22 系统代理失效快照修复 + SIGTERM 退出兜底：detect_conflict 先用 250ms TCP 探测本机代理端口是否真在监听，失效的 127.0.0.1:7897 不算冲突；删除 prev_snapshot/restore_snapshot，关系统代理不再把别的软件留下的死端口还原回去（只关指向本软件的），start_all/stop 强制重读系统代理状态。cleanup 超时 4s→8s（先关代理再停内核）。新增 SIGTERM/SIGINT/SIGHUP 处理（libc::signal + 原子标记 + 后台线程调 cleanup 后退出），kill/系统关机也能清理系统代理并停内核，避免孤儿 root 内核。真机点测：SIGTERM 后日志「收到退出信号…」、mihomo shutting down、utun/进程/系统代理全部清干净。

- 2026-12-22 首页当前节点/代理 IP 右侧空白减小：右列内容短（节点名/IP/服务商左对齐），原 1.75fr 在 980 窗约 502px、右半边空；改两列 1.18fr/1.32fr，右列约 409px（-93px），宽度匀给左列系统代理/代理模式/内核（两端对齐能填满）；代理 IP 与内核上下边框对齐不变。界面热更新，无需打包。

- 2026-12-22 查代理 IP 启动竞态修复：打开软件界面立刻查 IP、内核还在拉起（root 常驻约 5 秒）时，不再报「内核未运行」假失败；proxy_info 先 ensure_core 等内核起来再查，拉起失败才报真实原因。Rust 改动需打包。

- 2026-12-22 六页系统性紧凑（用户：6个菜单页都太大）：只收 padding/gap/字号/行高/按钮开关/列表行高一档，结构/颜色/延迟浅色不变。正文 15→14px、页头 58→46px/标题 21→18px、页面边距 8/10→6/8px、侧栏菜单 16px/44px→15px/38px（宽176不变）、开关 46×28→42×25、首页卡片 10/13→8/11px、节点卡高 56→48px、规则行 44→36px、设置行 padding 5/8→4/7px、日志 13px/1.7→12.5px/1.55 且列表高改按窗口算（calc(100vh-205px)，规则 calc(100vh-190px)）。首页列宽 1.18/1.32fr、代理 IP 与内核同行上下对齐不变；880 最小窗品牌名收至 12px/图标26px，不再超侧栏边框。界面热更新，无需打包。
- 2026-12-22 12:02 真机四项修复：TUN 接管验证认 macOS 分流路由（0/1+128.0/1 走 utun，default 仍走 en1 是正常）；自动换节点落盘、重启不选回死节点，root 内核 dial 超时靠尾随 core.log 触发换节点，查 IP 失败也主动换；开系统代理前真流量查出口 IP 验证节点（测速活≠真通）；系统代理被外部关闭不抢回（对标 CV guard 默认关）；root 内核存活 kill -0 真检查。Rust 改动需打包。
- 2026-12-22 桌面权限框根治（二）：热更新改数据目录后仍弹「访问桌面」，真凶是 core_bin/geo 查找无条件先探 env!("CARGO_MANIFEST_DIR")/../core——该路径编译时烘焙为 ~/Desktop/VueClashMimoV2/core，每次启动 exists() 探桌面就弹 TCC，且实际用的是桌面源码里的内核而非包内内核。已改 dev_core_dir() 只在 debug 构建返回该路径，release 恒 None、只用包内 resource_dir 内核/geo，兜底指向数据目录。Rust 改动需打包，启动不应再弹访问桌面。

- 2026-12-22 TUN 不弹框：点 TUN 开关直接开/关，不再弹应用内确认框（首页/设置页同一 toggleTun）；系统代理被占用时的接管确认框保留。首次安装特权助手仍需输一次系统管理员密码（系统框），之后零密码。界面热更新，无需打包。
- 2026-12-22 TUN 接管验证再修（看 error.log 最新错误）：12:14 真机 TUN 已接管（utun7 分流路由+198.19.0.1 流量进内核）仍被判失败回滚。根因 route-exclude-address 排除 127/8 时 mihomo 把分流路由拆成 1、2/7、4/6、8/5、16/4、32/3、64/2、128.0/1 多条，只认 0/1+128.0/1 两条验不过。判定改按走 utun 路由覆盖地址空间 >=90%（真机约 99.6%），并查 route get 8.8.8.8 界面；失败日志带 12 行路由证据。Rust 改动需打包。同期日志：查 IP 502 触发自动换到美国硅谷8 后 12:14:50 查到出口 IP，系统代理接管前真流量验证通过——那两项已通。

- 2026-12-23 全量扫描修复落地：state.json 原子写+备份恢复；订阅脏规则跳过（不再让 mihomo -t 整份失败）；sidecar 日志空行不再断流；自动拉起内核指数退避（永久失败 5 分钟重试）；关闭系统代理只关指向本软件端口的服务/协议；退出并行关代理+停内核；V1 种子下载后热重载；内核配置禁改控制口/listeners/tun.enable；热更新服务限流限行、单实例握手 nonce；core_running 用 libc::kill 免 fork；前端业务错误不弹全局框；最小窗 880×600 保持首页两列。TUN 特权助手新装用 v3 硬化解，老机器 v1/v2 助手继续免密沿用不强制升级弹框。真机点测系统代理接管/关闭、TUN 开/关与 utun 路由、退出清理均通过（单测 42/42、cargo 17/17）。

- 2026-12-24 核心三件事（系统代理 / TUN / 内核）独立 + 多网卡主用服务判定：
  ① 内核只跟 App 启动/退出绑定（启动即 root 常驻、退出清理），启动/退出竞态加 `quitting` 检查防孤儿内核；系统代理与 TUN 开关互不调用/互不改状态（系统代理开/关不碰 tun，TUN 开/关不碰系统代理，都不杀内核）。
  ② 热重载保留所选节点：每次配置热重载/切模式后 `apply_selection` 重新落 GLOBAL→PROXY→分组所选节点，智能分组内切节点也落盘 `selectedGroup/selectedNode`。
  ③ 查 IP 与接管前验证改走系统代理同一 mixed 端口（规则/全局=所选节点，直连=本地出口），移除 ip-check 专用 listener。
  ④ 系统代理打开直接接管，无冲突确认弹框（删 ConfirmDialog/toggle-force/CONFLICT 前缀），关闭只关本软件端口。
  ⑤ 多网卡主用服务判定：`active_service_name`（默认路由网卡→服务名）+ `ProxyOwner`，`state.systemProxyOn`/启动恢复/看门狗都只认主用服务，修复“非主用服务仍指 45617 导致 Wi-Fi 被改 7897 仍显示已连接、实际出口与节点不一致”。
  ⑥ 看门狗 2 秒只读主用服务，`desired_proxy=true` 期间被其他软件（Clash Verge 等）改走或关闭都重新接管回本软件端口（日志 30 秒节流），`set_system_proxy` 只写差异协议并回读补写最多 4 轮。真机点测（App 87168 / 内核 87223）：点系统代理无弹框直通 142.0.138.58、模拟改 Wi-Fi 7897 后 0.73 秒恢复 45617、三模式出口与 `proxy-info` 一致、TUN 开/关无弹框且内核 pid 不变/系统代理不受影响、SIGTERM 退出清理干净（单测 44/44、cargo 17/17）。

- 2026-12-24 与 Clash Verge 互斥（替代“看门狗 2 秒抢回”）：其他代理软件活着占用主用服务系统代理或它的 TUN 接管流量时，点开 V2 系统代理/TUN 直接拒绝并在开关下方显示原因（无弹框、不改任何设置、不抢、不杀内核），只有对方残留失效死端口才允许覆盖；看门狗改为 5 秒被动同步，发现对方占用或系统代理被外部关闭就只关指向本软件的 (服务,协议)、TUN 同步关闭、desired_proxy=false，不抢回；`state` 增 `systemProxyOwner/systemProxyOther`，首页未连接时显示“系统代理正由其他代理软件占用（…）· 本软件与它互斥未抢占”。真机点测双向互斥、V2 单独打开联网/查 IP、TUN 回归、重开 Verge 自动让出均通过（单测 44/44、cargo 18/18，App 94075 / 内核 94135，md5 `4cf8d8bd636cfd770e069755c833004e`）。

- 2026-12-25 代理互斥规范（只操作主用服务 + 租约 + 状态机）：① `RunState` 新增 `ProxyState(Off/Starting/Active/Yielded/Failed)` 单一事实源替代 `desired_proxy` 布尔；② 新增 `ProxyLease` 只记录 V2 实际写入的服务/host/port/generation/协议项，关闭只按租约且当前仍指向本软件才关，Clash Verge 写的 7897 绝不触碰，其他网卡旧版残留不顺手清理（改由设置页“旧版代理残留诊断”只读扫描→确认清理，新通道 `proxy-leftovers/cleanup-proxy-leftovers`）；③ `set_system_proxy` 开启强制实时识别主用服务、写前写后确认、主用变化/识别失败即取消并回滚，不再遍历全部网络服务；④ 外部占用（系统代理活端口或 IPv6/IPv4 TUN 接管；系统 VPN 不误判）时拒绝开启并置 Yielded，外部释放后只置 `externalReleased` 提示“外部代理已释放，V2 未自动恢复，请手动点击开启”，不自动恢复，手动点击才重新检查；⑤ 首页显示当前主用服务/系统代理归属/V2 状态/失败原因，前端只展示不自判；⑥ `config_tx` 增加并发事务锁 `TX_LOCK`，配置指纹只在原子提交成功后更新。验证：`npm test` 44/44、`cargo test` 21/21、`cargo check` 0 warning、release 81.73 MiB（md5 `7f23b07865a71dfa788934ca2135d619`）；真机（Clash Verge 运行占 7897 全程未动）：占 7897 时 V2 开系统代理/TUN 均拒绝、释放后 ≥60s 不自动恢复、Wi-Fi 空闲窗口手动打开 45617 且 baidu 200/gstatic 204、被 Verge guard 改回 7897 后 5 秒内让出且不杀内核、手动关闭只关 Wi-Fi、旧版 10G/Thunderbolt 45617 由诊断清理，收尾恢复 Wi-Fi 指向 Verge 7897。
- 2026-12-25 补充（看门狗严格只读）：`watchdog_loop` 已彻底移除 `set_system_proxy(false)` 写调用——无论检测到 Clash Verge 占用还是外部关闭，看门狗都不写 Wi-Fi 系统代理配置，只更新 UI 状态（Yielded/Off）、清终端环境、关自有 TUN（热重载不杀内核）；内部租约仅作记录，等用户手动关闭/重新开启时再按“当前仍指向本软件才处理”。真机复测：窗口期手动打开 45617 后经 45617 访问 baidu=200/gstatic=204；被 Verge guard 写回 7897 后 5 秒内让出且不写配置，Verge 进程/7897 全程未受影响。新包 md5 `a8a90e4797cb7751798713228b2d00f6`，已部署 Desktop 并热更新 `renderer-dist`；随后清理全部编译/缓存产物仅留源码。

## 工程设计资料

项目现状架构、产品范围、IPC/API 契约、代理网络与端口、状态事务、测试与发布门槛统一维护在 [`docs/engineering/`](docs/engineering/)：

- `00_PRODUCT_SCOPE.md`：产品目标、核心范围与 4K 体验验收边界。
- `01_AS_IS_ARCHITECTURE.md`：现有源码反向架构、模块职责、进程通信和端口。
- `02_IPC_API_CONTRACT.md`：54 个 IPC channel、参数/返回用途、状态数据来源与目标契约。
- `03_NETWORK_AND_PORTS.md`：代理流量路径、节点健康分层、端口与 4K 网络质量验证。
- `04_STATE_AND_TRANSACTION_DESIGN.md`：期望/观测/健康状态、事务边界、补偿和恢复。
- `05_TEST_AND_RELEASE_GATES.md`：测试层级、故障注入、发布阻断条件和缺陷分级。
- `06_REQUIREMENT_TRACEABILITY.md`：需求—接口—数据来源—测试追踪矩阵。

文档以当前源码为依据；“目标/待验证”不代表功能已经完成或测试已经通过。修改接口或功能时必须同步更新对应文档和测试。


## 工程开发流程

- `docs/engineering/07_DEVELOPMENT_WORKFLOW.md`：需求分析、审计评判、模块故障隔离、实施流程、自动化测试和发布门禁。
- `docs/engineering/08_CURRENT_AUDIT_REPORT.md`：本轮故障隔离审计结果、已修复项、仍未关闭的 P1 风险和验证边界。

## 安全项3修复：内核/geo 下载 SHA256 校验（2026-12-27）

- `scripts/fetch-core.mjs` 重写：mihomo 固定 v1.19.35、geo 固定 meta-rules-dat release 分支 commit `401afc32425fd96507007ce5ec3fd440a4566535`（2026-12-26 发布，该仓库只有滚动 latest 标签、无版本标签，故按 commit 固定），不再使用 `latest`。
- 全部固定 SHA256：下载内容先验哈希，不符拒绝且不落盘；内核 .gz 验过再解压，解压后落盘文件再验一次；已有文件每次复检哈希，正确才跳过，不符删除后重新下载。
- 哈希来源：GitHub 官方 Release 资产 digest（mihomo v1.19.35 的 `mihomo-darwin-arm64-v1.19.35.gz`；meta-rules-dat 2026-12-26 的 `geoip.dat`/`geosite.dat`），本地下载实测一致；解压后内核哈希由已验真的 .gz 解压计算。升级版本时必须同时更新版本号/commit 与全部哈希。
- 新增 `tests/fetch-core.test.mjs`（9 项，不联网）：固定版本/哈希、已有文件跳过/坏文件重下、下载哈希不符拒绝删文件、gz 双重校验。VM `node --test` 9/9 通过，并真实下载端到端校验通过、二次运行正确跳过。
- 注意：本地已有的旧 geo 文件与固定 commit 哈希不符时，下次打包会自动删除并重新下载固定版本，属预期行为。

## 安全修复 1+2+4（2026-12-27）
- 安全项1：`get-kernel-config` 不再把 controller `secret` 明文下发界面，直接删字段（保存回写本来就剔除 secret，不受影响）。
- 安全项2：`globalMerge` 与 `save-kernel-config` 共用同一份危险键黑名单（`FORBIDDEN_CONFIG_KEYS`，含 providers/external-ui/listeners/secret/external-controller/tun 等），保存时递归检查任意嵌套层级并拒绝；已保存的旧 globalMerge/override 在生成内核配置时也会剔除危险键，自定义 listeners 不再生效。注意：globalMerge 里写 proxies/proxy-groups/rules 现在会被拒绝（节点/分组/规则只由订阅生成）。
- 安全项4：订阅只许 `https://`（http 导入/刷新直接拒绝，旧 http 订阅需换 https 链接重新导入）；SSRF 内网拦截（localhost/私网/链路本地/CGNAT/保留段，IP 字面量与域名解析结果都查，重定向手动跟随、每一跳重查，解析出的公网 IP 钉住防 DNS rebinding）；下载错误只带域名、不带含 token 的完整 URL。

## 安全项5修复：热更新界面分级授权（2026-12-27）

- 问题：热更新界面（数据目录 `renderer-dist` 经 `http://127.0.0.1:47638` 加载，无签名）与打包界面共用同一 `bridge` 命令，capabilities 的 remote 放行后可调全部 54 个 IPC 通道，包括剪贴板、订阅原文、TUN、设置写入与内核控制。
- 修复（分级白名单，未做热更新签名）：`bridge` 入口按调用方窗口当前 URL 的 origin 分级（`src-tauri/src/ipc.rs` 的 `caller_tier`/`authorize_channel`，窗口对象由 Tauri 注入、前端伪造不了）。打包界面（`tauri://localhost` / `https://tauri.localhost`，debug 构建含 devUrl `localhost:5173`）全通道；热更新界面与认不出的来源（URL 读不到也算，fail-closed）只许 17 个只读/低风险通道：`client-error`、`diagnostics`、`global-script-status`、`helper-integrity`、`hide-window`、`logs`、`network-info`、`proxies`、`proxy-info`、`proxy-leftovers`、`read-traffic-log`、`rules-info`、`state`、`traffic-log-size`、`tx-status`、`version`、`wifi-info`。其余 37 个敏感通道（剪贴板 `copy-text`/`read-clipboard`、订阅 URL/原文 `get-sub-url`/`get-sub-profile` 及订阅增删改、`tun`、系统代理/内核控制 `toggle`/`toggle-force`/`mode`/`select-node`/`select-proxy`/`geo-update`、设置/配置写入 `settings`/`save-kernel-config`/`get-kernel-config`/`get-global-extend`/`save-global-extend`、规则写入、主动探测 `delay`/`speedtest`/`link-diag`/`node-health`/`node-detail`、文件动作等）只许打包界面，热更新界面调用返回 `FORBIDDEN:` 错误并写 error.log，不进 dispatch。新增通道默认不在白名单 = 热更新界面默认无权，须在 `REMOTE_ALLOWED_CHANNELS` 显式评估后添加。
- 行为变化：热更新界面变成只读查看（能看首页/节点/规则/日志/状态，不能切节点、开关代理/TUN、改设置、导入订阅）。要做敏感操作，删除数据目录 `renderer-dist` 后重启即回打包界面。`capabilities/default.json` 的 remote 仍只放行 `127.0.0.1:47638`（通道级授权在 bridge 入口执行，capabilities 分不出通道）。
- 验证：`ipc.rs` 新增 Rust 单测（origin 分级、白名单 17/敏感 37 分区完整、敏感通道热更新拒绝/打包放行），VM 独立 crate `cargo test` debug+release 3/3 通过；`tests/unit.test.mjs` 新增契约测试（remote 只放行 47638、白名单不含敏感通道、bridge 先授权后 dispatch）。VM 无 gdk-3.0，整包 `cargo check` 跑不了（Tauri Linux 依赖缺失），`WebviewWindow` 参数与 `window.url()` 签名按 tauri 2.13.1 源码核对；Mac 上需补跑 `cargo test` 与真机验证（热更新界面点开关应报 FORBIDDEN、打包界面正常）。
- 剩余风险：白名单内的只读数据（state 已脱敏订阅 raw/URL、diagnostics 已脱敏、logs/network-info/proxy-info 等）仍可被恶意热更新界面读取；`core:default` 权限对 remote origin 仍放行（Tauri core 的 event/window 等，非 app 通道）。彻底解决需热更新包签名校验，属后续项。

> 2026-12-27：修复 tests/unit.test.mjs engineering baseline 测试 rs 未定义（应为 rust）。

## P1/P2 骨架补齐（2026-12-27，未真机验证、未称正式版）

备份：`.backup-20261227-p1p2/`（改动前文件）。身份/端口/数据目录未动；系统代理/TUN 真机接管未动；订阅 URL/token 不进日志。

- P1 状态单一事实源：`runstate.rs` 新增 `verdict()` 裁决出口（effectiveProxy/effectiveTun/coreRunning/conflict，观测值优先、不假报已连接）；`state` 通道的 running/systemProxyOn/tun 只认裁决，tun 以 `run.tun` 为准不再用 state.json 副本；前端读 `runState.effectiveProxy/tun`，`state-contract.js` 强制校验 runState 裁决字段。
- P1 配置权威字段保护：`AUTHORITATIVE_CONFIG_KEYS`（mixed-port/allow-lan/mode/log-level/ipv6/unified-delay/external-controller/secret/tun/sniffer/dns/proxies/proxy-groups/rules/geo*）在 globalMerge/kernelConfigOverride 合并后按权威快照回填，listeners/external-ui* 兜底删除；保存入口黑名单不变（两道防线）。注意：globalMerge 里改 dns/sniffer/mode 等现在生成时不生效（应用管理），hosts 等非权威字段保留。
- P1 设置 effects 映射：`setting_effects()` 表驱动（port→reload-core+reapply-system-proxy、autostart→launch-agent、logLevel/allowLan/dnsOverride/ipv6/tunSettings→reload-config、subAutoUpdateHours→reschedule-sub-auto），只对真正变化的字段触发、去重；事务记录里写明本次 effects。
- P1 订阅自动更新+用量：`subAutoUpdateHours`（默认 24，0=关，1–168，设置页可选 0/6/12/24/72/168）；后台 `sub-auto-update-loop` 每 60 秒检查、到期走与手动相同的 `refresh-sub` 通道（https/SSRF/互斥/事务复用），失败 1 小时内不重试、日志只记订阅名。旧订阅无 updatedAt 时启动约 1 分钟后补更新一次。用量：解析 subscription-userinfo 为 upload/downloadBytes/used/total/remaining/expireAt+updatedAt，订阅卡新增剩余与下次自动更新时间。
- P2 连接页：新增「连接」菜单页（目标/进程/网络/出口链/规则/上下行，搜索，关闭单条）；新通道 `connections`（只读脱敏，热更新白名单 17→18）与 `close-connection`（敏感，只许打包界面）；通道总数 54→56。内核未运行时显示空列表不报错。
- P2 日志实时推送：应用日志批量推送 `log-batch`（error/warning 立即、其余 500ms 合并，带 seq 去重），前端增量追加；内核 stdout 直写 core.log 的行仍靠 logs 轮询校准（未做文件尾随推送）。
- P2 前端拆组件：新增 `components/ConnectionsPage.vue`；格式化函数抽到 `src/format.js`（fmtGB/fmtExpire/pct/fmtBytes）。App.vue 仍是大文件，六页状态/逻辑未进一步拆分。
- 测试：Rust 新增 verdict/权威字段/effects/连接脱敏/自动更新到期/用量解析单测；`tests/unit.test.mjs` 新增 5 组 P1/P2 契约测试并更新通道计数 18/56。VM 无 cargo、Mac 无终端权限，本轮未跑完整 `npm test`/`cargo test`/真机点测，需打包后在 Mac 验证（见 BUG_LOG 未验证项）。
