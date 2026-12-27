// 安全项契约测试（2026-12-27）：热更新 Ed25519 签名 + 订阅 URL 落盘加密。
// Rust 侧行为由 security.rs/state_store.rs 内置单测覆盖；这里锁跨文件契约：
// 公钥内置且与签名脚本配对、验签在启动/轮询/逐请求三处、落盘变换在
// state_store 统一入口、脱敏丢 urlEnc、package.json 构建自动签名。
import test from 'node:test'
import assert from 'node:assert'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import crypto from 'node:crypto'
import { execFileSync } from 'node:child_process'

const read = p => fs.readFileSync(new URL(p, import.meta.url), 'utf8')
const readApp = () => {
  let s = read('../src-tauri/src/app.rs')
  return s.replace(/^include!\("([^"]+)"\);$/gm, (_, rel) =>
    fs.readFileSync(new URL('../src-tauri/src/' + rel, import.meta.url), 'utf8').replace(/\n$/, ''))
}

test('热更新签名: 公钥内置, 私钥不在项目内, 脚本签名可被公钥验', () => {
  const sec = read('../src-tauri/src/security.rs')
  const m = sec.match(/HOT_UPDATE_PUBKEY_HEX: &str =\s*"([0-9a-f]{64})"/)
  assert.ok(m, 'security.rs 必须内置 32 字节 Ed25519 公钥 hex')
  const script = read('../scripts/sign-hot-update.mjs')
  assert.match(script, /\.clash-mimo-v1-hot-signing\.pem/)
  assert.match(script, /chmodSync\(keyPath, 0o600\)/)
  // 项目里不许出现私钥材料
  for (const f of ['../scripts/sign-hot-update.mjs', '../src-tauri/src/security.rs', '../package.json']) {
    assert.doesNotMatch(read(f), /BEGIN (?:EC |RSA )?PRIVATE KEY/, f)
  }
  // 脚本真签一份临时 dist，清单签名能用对应公钥验过、改文件后哈希对不上
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hot-sign-'))
  const keyFile = path.join(dir, 'key.pem')
  execFileSync(process.execPath, [new URL('../scripts/sign-hot-update.mjs', import.meta.url).pathname, '--init-key'],
    { env: { ...process.env, HOT_SIGN_KEY: keyFile } })
  assert.equal(fs.statSync(keyFile).mode & 0o777, 0o600)
  fs.mkdirSync(path.join(dir, 'dist/assets'), { recursive: true })
  fs.writeFileSync(path.join(dir, 'dist/index.html'), '<html>hi</html>')
  fs.writeFileSync(path.join(dir, 'dist/assets/app.js'), 'console.log(1)')
  execFileSync(process.execPath,
    [new URL('../scripts/sign-hot-update.mjs', import.meta.url).pathname, path.join(dir, 'dist')],
    { env: { ...process.env, HOT_SIGN_KEY: keyFile } })
  const manifest = fs.readFileSync(path.join(dir, 'dist/hot-manifest.json'))
  const sig = Buffer.from(fs.readFileSync(path.join(dir, 'dist/hot-manifest.sig'), 'utf8').trim(), 'base64')
  const pub = crypto.createPublicKey(crypto.createPrivateKey(fs.readFileSync(keyFile, 'utf8')))
  assert.ok(crypto.verify(null, manifest, pub, sig), '清单签名必须能验过')
  const doc = JSON.parse(manifest)
  assert.equal(doc.version, 1)
  assert.equal(doc.files['index.html'],
    crypto.createHash('sha256').update('<html>hi</html>').digest('hex'))
  fs.rmSync(dir, { recursive: true, force: true })
})

test('热更新签名: 启动/轮询/逐请求三处验签, 不对回打包界面', () => {
  const rs = readApp()
  const hot = rs.slice(rs.indexOf('fn serve_hot_conn'), rs.indexOf('fn start_hot_update') + 6000)
  assert.match(hot, /verify_hot_dist\(dist\)/, '逐请求验签')
  assert.match(hot, /manifest\.allows\(&rel, &body\)/, '只提供清单内文件')
  assert.match(rs, /match crate::security::verify_hot_dist\(&dist\)/, '启动先验签再导航')
  assert.match(rs, /verify_hot_dist\(&watch_dist\)/, '轮询变化验签')
  assert.match(rs, /navigate_bundled\(&app_watch\)/, '签名不对回打包界面')
  assert.match(rs, /tauri:\/\/localhost\//)
  assert.doesNotMatch(rs, /无签名界面只读/, '旧无签名文案必须清掉')
  const pkg = JSON.parse(read('../package.json'))
  assert.match(pkg.scripts.build, /sign-hot-update\.mjs --if-key renderer-dist/, '构建自动签名')
  assert.match(pkg.scripts['sign:hot'], /sign-hot-update\.mjs renderer-dist/)
})

test('订阅加密: 落盘统一变换 urlEnc, 读盘解密, 备份先加密, 脱敏丢 urlEnc', () => {
  const store = read('../src-tauri/src/state_store.rs')
  assert.match(store, /encrypt_state_urls\(state, parent\)/, 'save_atomic 统一加密')
  assert.match(store, /encrypt_state_urls\(&old_state, parent\)/, '旧文件进 .bak 前先加密')
  assert.match(store, /scrub_plaintext_state_file/, '旧 .bak 明文原地迁移')
  const sec = read('../src-tauri/src/security.rs')
  assert.match(sec, /CHACHA20_POLY1305/)
  assert.match(sec, /state-key\.bin/)
  assert.match(sec, /0o600/)
  assert.match(sec, /decrypt_state_urls/)
  const rs = readApp()
  assert.match(rs, /decrypt_state_urls\(&mut st, &data_dir\(\)\)/, '主文件读入解密')
  assert.match(rs, /scrub_plaintext_state_file\(&bak\)/, '启动清理备份明文')
  assert.match(rs, /o\.remove\("urlEnc"\)/, '界面脱敏丢 urlEnc')
  // ring 是已有传递依赖的直接引用，不新增下载
  assert.match(read('../src-tauri/Cargo.toml'), /^ring = "0\.17"$/m)
  assert.match(read('../src-tauri/src/lib.rs'), /mod security;/)
})

test('未签名发布: 第三方许可随包, 发布说明写右键打开, 文档实体化无断链', () => {
  const conf = JSON.parse(read('../src-tauri/tauri.conf.json'))
  const res = conf.bundle.resources
  assert.equal(res['../LICENSE'], 'LICENSE')
  assert.equal(res['../licenses/THIRD_PARTY_NOTICES.md'], 'licenses/THIRD_PARTY_NOTICES.md')
  assert.equal(res['../licenses/GPL-3.0.txt'], 'licenses/GPL-3.0.txt')
  assert.match(read('../licenses/THIRD_PARTY_NOTICES.md'), /mihomo[\s\S]*GPL-3\.0/)
  assert.match(read('../licenses/GPL-3.0.txt'), /GNU GENERAL PUBLIC LICENSE/)
  const notes = read('../RELEASE_NOTES.md')
  assert.match(notes, /没有 Apple 开发者签名/)
  assert.match(notes, /右键/)
  assert.match(notes, /仅 Apple Silicon/)
  assert.match(read('../docs/RELEASE.md'), /--bundles dmg/)
  assert.match(read('../docs/RELEASE.md'), /gh release create v1\.0\.0/)
  for (const f of ['01_AS_IS_ARCHITECTURE.md','04_STATE_AND_TRANSACTION_DESIGN.md','05_TEST_AND_RELEASE_GATES.md','06_REQUIREMENT_TRACEABILITY.md','07_DEVELOPMENT_WORKFLOW.md','08_CURRENT_AUDIT_REPORT.md','09_MASTER_REMEDIATION_BACKLOG.md']) {
    assert.ok(read('../docs/engineering/' + f).length > 1000, f + ' 实体化')
  }
})
