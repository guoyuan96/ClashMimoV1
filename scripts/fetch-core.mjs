// 打包前下载官方 mihomo darwin-arm64 内核 + geo 数据库，全部固定版本 + 固定 SHA256 校验。
// 安全项3：下载内容哈希不符直接拒绝且不落盘；已有文件复检哈希，不符删掉重下。
//
// 哈希来源（2026-12-27 核对）：
// - mihomo v1.19.35 的 .gz 哈希 = GitHub 官方 Release 资产 digest
//   （api.github.com/repos/MetaCubeX/mihomo/releases/tags/v1.19.35 中
//    mihomo-darwin-arm64-v1.19.35.gz 的 digest 字段），本地下载实测一致。
// - 解压后内核哈希 = 上面已验真的 .gz 本地解压后计算，用于复检已有内核文件。
// - geo：meta-rules-dat 只有滚动的 latest 标签（无版本标签），故固定到 release 分支
//   commit 401afc32425fd96507007ce5ec3fd440a4566535（2026-12-26 发布），
//   哈希 = 该日 GitHub Release 资产 geoip.dat / geosite.dat 的 digest，
//   本地按 commit 下载实测一致。不再使用 latest。
// 升级版本时必须同时更新版本号/commit 与全部哈希，缺一不可。
import crypto from 'node:crypto'
import fs from 'node:fs'
import path from 'node:path'
import zlib from 'node:zlib'
import { fileURLToPath, pathToFileURL } from 'node:url'

export const CORE_VERSION = 'v1.19.35'
export const GEO_COMMIT = '401afc32425fd96507007ce5ec3fd440a4566535' // meta-rules-dat release 分支，2026-12-26

export const JOBS = [
  {
    name: 'mihomo 内核',
    url: `https://github.com/MetaCubeX/mihomo/releases/download/${CORE_VERSION}/mihomo-darwin-arm64-${CORE_VERSION}.gz`,
    out: 'core/mihomo-darwin-arm64',
    gz: true,
    exec: true,
    // 下载到的 .gz 的 SHA256（官方 Release digest）
    sha256: '82964a173f0c8741e22cf361dd9b78da1e8840c02ec0a1af6b5aa849a684aed7',
    // 解压后落盘文件的 SHA256（由上面已验真的 .gz 解压计算），复检已有文件用
    outSha256: '059cdc6ea7b10b4fdbf61be6541160a833a095f53ba1618aec3363a8c37c0f05',
  },
  {
    name: 'geoip.dat',
    url: `https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/${GEO_COMMIT}/geoip.dat`,
    out: 'core/geo/geoip.dat',
    sha256: 'ee2eef2e340ee28729eb2a81929e20fc4662a98151f893f1a04bf4b275606ffc',
    outSha256: 'ee2eef2e340ee28729eb2a81929e20fc4662a98151f893f1a04bf4b275606ffc',
  },
  {
    name: 'geosite.dat',
    url: `https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/${GEO_COMMIT}/geosite.dat`,
    out: 'core/geo/geosite.dat',
    sha256: '5a67d1b24133ff2ca10a90297c80f4bc57cbb0d8363efe05b22a361f355011fd',
    outSha256: '5a67d1b24133ff2ca10a90297c80f4bc57cbb0d8363efe05b22a361f355011fd',
  },
]

export function sha256(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex')
}

// 哈希不符抛错，调用方不得把该内容落盘
export function verifyBuffer(buf, expected, label) {
  const actual = sha256(buf)
  if (actual !== expected) {
    throw new Error(`${label} SHA256 不符，拒绝使用。期望 ${expected}，实际 ${actual}`)
  }
  return actual
}

// 确保单个文件就绪：已有且哈希对 -> 跳过；已有但哈希不对 -> 删除后重下；
// 下载哈希不对 -> 抛错且不留下文件。fetchImpl 可注入便于测试。
export async function ensureJob(job, root, fetchImpl = fetch) {
  const dest = path.join(root, job.out)
  if (fs.existsSync(dest)) {
    const existing = fs.readFileSync(dest)
    if (existing.length > 0 && sha256(existing) === job.outSha256) {
      console.log('已有且哈希正确，跳过', job.out)
      return { status: 'skipped', out: job.out }
    }
    console.log('已有文件哈希不符，删除后重新下载', job.out)
    fs.rmSync(dest, { force: true })
  }
  console.log('下载', job.url)
  const r = await fetchImpl(job.url, { redirect: 'follow' })
  if (!r.ok) throw new Error(`下载失败 ${r.status} ${job.url}`)
  const downloaded = Buffer.from(await r.arrayBuffer())
  // 先验下载内容本身，验不过直接拒绝，不解压、不落盘
  verifyBuffer(downloaded, job.sha256, job.name)
  const buf = job.gz ? zlib.gunzipSync(downloaded) : downloaded
  // 再验最终落盘内容（内核为解压后），双重把关
  verifyBuffer(buf, job.outSha256, `${job.name}（落盘文件）`)
  fs.mkdirSync(path.dirname(dest), { recursive: true })
  const tmp = `${dest}.tmp-${process.pid}`
  try {
    fs.writeFileSync(tmp, buf)
    if (job.exec) fs.chmodSync(tmp, 0o755)
    fs.renameSync(tmp, dest)
  } catch (e) {
    fs.rmSync(tmp, { force: true })
    throw e
  }
  console.log('完成', job.out, buf.length, '字节，SHA256 已校验')
  return { status: 'downloaded', out: job.out }
}

export async function fetchAll(root, fetchImpl = fetch) {
  for (const job of JOBS) await ensureJob(job, root, fetchImpl)
  console.log('内核与 geo 就绪（固定版本，SHA256 全部校验通过）')
}

const isMain = process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href
if (isMain) {
  const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..')
  await fetchAll(root)
}
