# 发布流程（未签名 DMG + GitHub Release）

决定：不购买 Apple 开发者账号，不签名、不公证。发布说明写清未签名与右键打开（见根目录 `RELEASE_NOTES.md`）。

## 1. 打包 DMG（在 Mac 终端，先 Cmd+Q 退出旧版）

```bash
cd ~/Desktop/ClashMimoV1 && node scripts/fetch-core.mjs && npm test && cargo test --manifest-path src-tauri/Cargo.toml && npm run tauri -- build --target aarch64-apple-darwin --bundles dmg && ls -lh src-tauri/target/aarch64-apple-darwin/release/bundle/dmg/ && shasum -a 256 src-tauri/target/aarch64-apple-darwin/release/bundle/dmg/*.dmg
```

产物在 `src-tauri/target/aarch64-apple-darwin/release/bundle/dmg/`，文件名形如 `ClashMimoV1_1.0.0_aarch64.dmg`。记下 SHA-256，填到 Release 说明。

注意：不要用 `npm run pack` 做日常 .app 打包（它连 DMG 一起打）；日常只打 .app 用 `--bundles app`。发布时才打 DMG。

## 2. 本地 Git 提交（在 Mac 终端）

```bash
cd ~/Desktop/ClashMimoV1 && git status --short && git add -A && git status --short && git commit -m "ClashMimoV1 v1.0.0: 未签名发布准备（第三方许可随包/发布说明/文档实体化）" && git log --oneline -3
```

提交前确认 `git status` 里没有订阅、state.json、密钥、备份文件（`.gitignore` 已覆盖 `*.bak*`、`.backup-*/`、`state.json`、`state-key.bin`、`controller.secret`、`core/` 内核与 geo、`node_modules/`、`target/`、DMG）。

## 3. 推 GitHub 并建 Release

仓库不存在时先建（已存在跳过第一条）：

```bash
cd ~/Desktop/ClashMimoV1 && gh repo create guoyuan96/ClashMimoV1 --public --source=. --remote=origin --push
```

已存在时推送并发布：

```bash
cd ~/Desktop/ClashMimoV1 && git push -u origin main && gh release create v1.0.0 src-tauri/target/aarch64-apple-darwin/release/bundle/dmg/*.dmg --title "ClashMimoV1 v1.0.0" --notes-file RELEASE_NOTES.md
```

推送连不上时先确认终端代理指向正在运行的代理（Clash Verge 7897 或本软件 47617），不要指向已关闭的端口。

## 4. 发布后核对

- Release 页能下载 DMG，SHA-256 与本地一致。
- 另一台/新用户目录下载后按右键打开能启动（未签名拦截属预期）。
- 应用包内 `Contents/Resources/licenses/` 有 `THIRD_PARTY_NOTICES.md` 与 `GPL-3.0.txt`，`Contents/Resources/LICENSE` 存在。
