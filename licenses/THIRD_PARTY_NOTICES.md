# Third-Party Notices / 第三方许可说明

ClashMimoV1 本应用代码按仓库根目录 `LICENSE`（MIT）发布。以下第三方组件随应用包分发或被链接，各自按其上游许可，不因打包而改变许可。完整 GPL-3.0 文本见同目录 `GPL-3.0.txt`；MIT 文本见根目录 `LICENSE` 同款条款（各组件版权归其作者）。

## 随包分发的二进制与数据

| 组件 | 版本/固定点 | 来源 | 许可 | 随包路径 |
|---|---|---|---|---|
| mihomo 内核 | v1.19.35（darwin-arm64，SHA-256 固定校验，见 `scripts/fetch-core.mjs`） | https://github.com/MetaCubeX/mihomo | GPL-3.0 | `Contents/Resources/core/mihomo-darwin-arm64` |
| GeoIP 数据 `geoip.dat` | meta-rules-dat release 分支 commit `401afc32425fd96507007ce5ec3fd440a4566535`（SHA-256 固定校验） | https://github.com/MetaCubeX/meta-rules-dat | GPL-3.0 | `Contents/Resources/core/geo/geoip.dat` |
| GeoSite 数据 `geosite.dat` | 同上 commit（SHA-256 固定校验） | https://github.com/MetaCubeX/meta-rules-dat | GPL-3.0 | `Contents/Resources/core/geo/geosite.dat` |

mihomo 与 geo 数据的源代码/数据来源即上表上游仓库对应版本；本应用未修改 mihomo 二进制，未修改 geo 数据文件。

## 链接/打包的开源库（直接依赖）

| 库 | 用途 | 许可 |
|---|---|---|
| Tauri 2 / @tauri-apps/api / @tauri-apps/cli | 桌面容器与 IPC | MIT OR Apache-2.0 |
| Vue 3 / @vue/compiler-sfc | 界面 | MIT |
| Vite / @vitejs/plugin-vue | 构建（开发期） | MIT |
| serde / serde_json | Rust 序列化 | MIT OR Apache-2.0 |
| serde_yaml | YAML 解析 | MIT OR Apache-2.0 |
| chrono | 时间 | MIT OR Apache-2.0 |
| reqwest（rustls） | HTTPS 订阅下载 | MIT OR Apache-2.0 |
| ring | Ed25519 验签、ChaCha20-Poly1305 | ISC-style（ring 许可，见其上游 LICENSE） |
| libc | 系统调用 | MIT OR Apache-2.0 |

传递依赖的许可随各上游仓库，版本锁定在 `package-lock.json` 与 `src-tauri/Cargo.lock`。

## 说明

- 本应用与 MetaCubeX、mihomo、Clash Verge 无隶属或背书关系；名称中的 Clash 仅说明配置兼容性。
- 应用包未做 Apple 签名与公证（无开发者账号，见 `RELEASE_NOTES.md`）；许可文件随包放在 `Contents/Resources/licenses/`。
