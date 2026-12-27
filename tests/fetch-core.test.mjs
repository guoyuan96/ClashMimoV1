// 安全项3：内核/geo 下载 SHA256 校验的单元测试（不联网，fetch 注入假实现）
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import test from 'node:test'
import zlib from 'node:zlib'
import { CORE_VERSION, GEO_COMMIT, JOBS, ensureJob, sha256, verifyBuffer } from '../scripts/fetch-core.mjs'

function tmpRoot() {
  return fs.mkdtempSync(path.join(os.tmpdir(), 'fetch-core-test-'))
}
function fakeFetch(buf, ok = true, status = 200) {
  return async () => ({ ok, status, arrayBuffer: async () => buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength) })
}
function plainJob(content) {
  return { name: 'test.dat', url: 'https://example.invalid/test.dat', out: 'core/geo/test.dat', sha256: sha256(content), outSha256: sha256(content) }
}

test('固定版本与固定哈希：不用 latest，哈希为 64 位十六进制', () => {
  assert.match(CORE_VERSION, /^v\d+\.\d+\.\d+$/)
  assert.match(GEO_COMMIT, /^[0-9a-f]{40}$/)
  assert.equal(JOBS.length, 3)
  for (const j of JOBS) {
    assert.ok(!j.url.includes('/latest/'), `URL 不得用 latest: ${j.url}`)
    assert.match(j.sha256, /^[0-9a-f]{64}$/)
    assert.match(j.outSha256, /^[0-9a-f]{64}$/)
  }
  assert.ok(JOBS[0].url.includes(CORE_VERSION))
  assert.ok(JOBS[1].url.includes(GEO_COMMIT) && JOBS[2].url.includes(GEO_COMMIT))
})

test('verifyBuffer：哈希对通过，不对抛错', () => {
  const buf = Buffer.from('hello')
  assert.equal(verifyBuffer(buf, sha256(buf), 'x'), sha256(buf))
  assert.throws(() => verifyBuffer(buf, '0'.repeat(64), 'x'), /SHA256 不符/)
})

test('已有文件哈希正确：跳过，不发请求', async () => {
  const root = tmpRoot()
  const content = Buffer.from('good-geo')
  const job = plainJob(content)
  fs.mkdirSync(path.join(root, 'core/geo'), { recursive: true })
  fs.writeFileSync(path.join(root, job.out), content)
  const noFetch = async () => { throw new Error('不应发请求') }
  const r = await ensureJob(job, root, noFetch)
  assert.equal(r.status, 'skipped')
})

test('已有文件哈希不符：删除并重新下载替换', async () => {
  const root = tmpRoot()
  const content = Buffer.from('good-geo')
  const job = plainJob(content)
  fs.mkdirSync(path.join(root, 'core/geo'), { recursive: true })
  fs.writeFileSync(path.join(root, job.out), Buffer.from('tampered'))
  const r = await ensureJob(job, root, fakeFetch(content))
  assert.equal(r.status, 'downloaded')
  assert.deepEqual(fs.readFileSync(path.join(root, job.out)), content)
})

test('下载内容哈希不符：拒绝且不留下文件', async () => {
  const root = tmpRoot()
  const job = plainJob(Buffer.from('expected'))
  await assert.rejects(() => ensureJob(job, root, fakeFetch(Buffer.from('evil'))), /SHA256 不符/)
  assert.equal(fs.existsSync(path.join(root, job.out)), false)
})

test('已有坏文件 + 下载也坏：拒绝且坏文件已被删、不留新文件', async () => {
  const root = tmpRoot()
  const job = plainJob(Buffer.from('expected'))
  fs.mkdirSync(path.join(root, 'core/geo'), { recursive: true })
  fs.writeFileSync(path.join(root, job.out), Buffer.from('tampered'))
  await assert.rejects(() => ensureJob(job, root, fakeFetch(Buffer.from('evil'))), /SHA256 不符/)
  assert.equal(fs.existsSync(path.join(root, job.out)), false)
})

test('下载 HTTP 失败：抛错且不留下文件', async () => {
  const root = tmpRoot()
  const job = plainJob(Buffer.from('expected'))
  await assert.rejects(() => ensureJob(job, root, fakeFetch(Buffer.alloc(0), false, 404)), /下载失败 404/)
  assert.equal(fs.existsSync(path.join(root, job.out)), false)
})

test('gz 内核：验 .gz 哈希后解压，落盘内容再验哈希且可执行', async () => {
  const root = tmpRoot()
  const bin = Buffer.from('#!/bin/sh\necho core\n')
  const gz = zlib.gzipSync(bin)
  const job = { name: 'core', url: 'https://example.invalid/core.gz', out: 'core/mihomo-darwin-arm64', gz: true, exec: true, sha256: sha256(gz), outSha256: sha256(bin) }
  const r = await ensureJob(job, root, fakeFetch(gz))
  assert.equal(r.status, 'downloaded')
  assert.deepEqual(fs.readFileSync(path.join(root, job.out)), bin)
  assert.ok(fs.statSync(path.join(root, job.out)).mode & 0o100, '应有可执行位')
})

test('gz 内核：.gz 哈希不符在解压前就拒绝', async () => {
  const root = tmpRoot()
  const bin = Buffer.from('bin')
  const job = { name: 'core', url: 'https://example.invalid/core.gz', out: 'core/mihomo-darwin-arm64', gz: true, exec: true, sha256: '0'.repeat(64), outSha256: sha256(bin) }
  await assert.rejects(() => ensureJob(job, root, fakeFetch(zlib.gzipSync(bin))), /SHA256 不符/)
  assert.equal(fs.existsSync(path.join(root, job.out)), false)
})
