# ClashMimoV1 v1.0.0 发布说明

## 是什么

macOS 代理客户端（Tauri + Rust + Vue，内置 mihomo v1.19.35 内核）。系统代理与 TUN 独立开关，内核常驻，退出还原接管前网络配置并清理终端代理注入。

## 系统要求

- **仅 Apple Silicon（arm64）**：M1 及以后芯片。Intel Mac 不能运行。
- macOS 11.0 及以上。

## 未签名说明（重要）

本应用**没有 Apple 开发者签名，也没有公证**（不购买开发者账号）。从 GitHub 下载后首次打开，macOS 会提示“无法验证开发者”或“已损坏，无法打开”，这是未签名应用的正常拦截，不代表文件损坏。

打开方法（任选其一）：

1. **右键打开**：在 Finder 里右键（或按住 Control 点击）`ClashMimoV1.app` →「打开」→ 弹窗里再点「打开」。只需第一次这样做，之后双击即可。
2. 若仍被拦：系统设置 → 隐私与安全性 → 拉到下方找到 ClashMimoV1 被拦截的提示 → 点「仍要打开」，再确认。
3. 若提示“已损坏”：在终端执行 `xattr -dr com.apple.quarantine /Applications/ClashMimoV1.app` 后再打开（路径按实际安装位置改）。

只从本仓库 GitHub Release 下载，不要用来源不明的副本；Release 页附 SHA-256，下载后可核对：`shasum -a 256 ClashMimoV1_1.0.0_aarch64.dmg`。

## 首次使用

- 首次启动为空订阅，在「订阅」页添加自己的 https 订阅链接（只支持 https）。
- 系统代理直接开关；与 Clash Verge 等其他代理软件互斥，对方占用时本软件拒绝接管并显示原因，不抢占。
- TUN 首次开启需输入一次管理员密码安装特权助手，之后开关 TUN 不再输密码。
- 退出程序（Cmd+Q）会还原接管前的系统代理、清理终端注入、停内核；点窗口 X 只是隐藏。

## 许可

本应用代码 MIT。内置 mihomo 内核与 geo 数据为第三方组件（GPL-3.0），许可全文随包在应用内 `Contents/Resources/licenses/`，说明见仓库 `licenses/THIRD_PARTY_NOTICES.md`。

## 已知限制

- 仅 arm64；未签名未公证（见上）。
- 热更新界面只读，敏感操作用打包界面。
- 订阅自动更新默认 24 小时，可在设置关闭。
