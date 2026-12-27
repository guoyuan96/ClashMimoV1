#!/usr/bin/env node
// 热更新界面签名（2026-12-27 安全项）：给 renderer-dist 生成
// hot-manifest.json（每文件 SHA-256）+ hot-manifest.sig（Ed25519 签名，base64）。
// 应用内置公钥（src-tauri/src/security.rs HOT_UPDATE_PUBKEY_HEX）验签，
// 签名不对/文件被换一律拒绝加载热更新、回打包界面。
//
// 私钥只在本机 ~/.clash-mimo-v1-hot-signing.pem（0600，不进项目、不进应用、
// 不提交 Git）。丢了私钥：--init-key 生成新对 -> 把打印的公钥 hex 换进
// security.rs -> 重新打包 -> 重新签名同步；在此之前热更新不可用（打包界面照常）。
//
// 用法：
//   node scripts/sign-hot-update.mjs [renderer-dist 目录]   签名（默认 renderer-dist）
//   node scripts/sign-hot-update.mjs --if-key [目录]        有私钥才签（npm run build 用），
//                                                           没私钥只警告不失败，但该 dist 同步过去会被应用拒绝
//   node scripts/sign-hot-update.mjs --init-key             生成新密钥对（已有私钥时拒绝覆盖）
// 环境变量 HOT_SIGN_KEY 可指定私钥路径（测试/轮换用）。
import crypto from 'node:crypto'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

const MANIFEST = 'hot-manifest.json'
const SIGNATURE = 'hot-manifest.sig'
const keyPath = process.env.HOT_SIGN_KEY || path.join(os.homedir(), '.clash-mimo-v1-hot-signing.pem')
const args = process.argv.slice(2)
const ifKey = args.includes('--if-key')
const initKey = args.includes('--init-key')
const dist = path.resolve(args.find(a => !a.startsWith('--')) || 'renderer-dist')

function publicKeyHex(privateKey) {
  const der = crypto.createPublicKey(privateKey).export({ type: 'spki', format: 'der' })
  return der.subarray(der.length - 32).toString('hex')
}

if (initKey) {
  if (fs.existsSync(keyPath)) {
    console.error(`私钥已存在，拒绝覆盖：${keyPath}（要轮换先把旧私钥改名备份）`)
    process.exit(1)
  }
  const { privateKey } = crypto.generateKeyPairSync('ed25519')
  fs.writeFileSync(keyPath, privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600 })
  console.log(`私钥已生成（0600）：${keyPath}`)
  console.log(`公钥 hex（换进 src-tauri/src/security.rs 的 HOT_UPDATE_PUBKEY_HEX 后重新打包）：`)
  console.log(publicKeyHex(privateKey))
  process.exit(0)
}

if (!fs.existsSync(path.join(dist, 'index.html'))) {
  console.error(`找不到 ${path.join(dist, 'index.html')}，先 npm run build`)
  process.exit(1)
}
if (!fs.existsSync(keyPath)) {
  const msg = `热更新签名私钥不存在：${keyPath}（生成：node scripts/sign-hot-update.mjs --init-key，然后把公钥换进 security.rs 并重新打包）`
  if (ifKey) { console.warn(`警告：${msg}；本次构建未签名，同步到数据目录会被应用拒绝加载`); process.exit(0) }
  console.error(msg)
  process.exit(1)
}
// 私钥权限收紧到 0600（首次交付/拷贝后权限可能过宽）
try { fs.chmodSync(keyPath, 0o600) } catch {}
const privateKey = crypto.createPrivateKey(fs.readFileSync(keyPath, 'utf8'))

const files = {}
const walk = (dir, rel) => {
  for (const name of fs.readdirSync(dir).sort()) {
    const full = path.join(dir, name)
    const r = rel ? `${rel}/${name}` : name
    if (fs.statSync(full).isDirectory()) walk(full, r)
    else if (r !== MANIFEST && r !== SIGNATURE) {
      files[r] = crypto.createHash('sha256').update(fs.readFileSync(full)).digest('hex')
    }
  }
}
walk(dist, '')
const manifestBytes = Buffer.from(JSON.stringify({ version: 1, files }, null, 2) + '\n')
const sig = crypto.sign(null, manifestBytes, privateKey)
fs.writeFileSync(path.join(dist, MANIFEST), manifestBytes)
fs.writeFileSync(path.join(dist, SIGNATURE), sig.toString('base64') + '\n')
console.log(`热更新已签名：${Object.keys(files).length} 个文件，清单 ${path.join(dist, MANIFEST)}`)
console.log(`公钥 hex：${publicKeyHex(privateKey)}（须与 security.rs 内置公钥一致，否则应用拒绝加载）`)
