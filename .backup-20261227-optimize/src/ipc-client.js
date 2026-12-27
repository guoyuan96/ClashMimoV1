/** A bounded wait for one IPC call. Timing out this caller does not cancel or mutate other calls. */
// P1-001：写操作超时后后端可能仍在执行并落盘，错误必须明确「结果未知、刷新状态核对、不要立即重复提交」；
// 只读查询超时仅提示可重试。写命令清单与 Rust 侧 is_mutating_channel 保持同一口径。
const WRITE_CHANNELS = new Set([
  'toggle', 'toggle-force', 'tun', 'settings', 'import-sub', 'refresh-sub', 'switch-sub', 'delete-sub',
  'rename-sub', 'reorder-subs', 'select-node', 'select-proxy', 'add-rule', 'delete-rule', 'restore-rules',
  'save-global-extend', 'save-kernel-config', 'save-sub-profile', 'save-traffic-log', 'mode', 'clear-logs',
  'cleanup-proxy-leftovers', 'geo-update', 'tx-retry', 'export-diagnostics'
])
export function isWriteChannel(channel) { return WRITE_CHANNELS.has(channel) }
// P1-001：写通道请求级幂等 ID。每次写调用带一个 requestId；如果超时（结果未知）后用户重试同一写操作，
// 复用同一个 requestId，后端用结果缓存重放「已执行」的结果或提示「仍在处理中」，不会重复落盘。
const WRITE_RECONCILE_MS = 5 * 60 * 1000
const pendingWriteIds = new Map()
let requestSeq = 0
export function newRequestId() {
  try {
    if (globalThis.crypto && typeof globalThis.crypto.randomUUID === 'function') return 'req-' + globalThis.crypto.randomUUID()
  } catch { /* fall through */ }
  requestSeq += 1
  return `req-${Date.now().toString(36)}-${requestSeq}-${Math.random().toString(36).slice(2, 10)}`
}
function writeKey(channel, arg) {
  let payload
  try { payload = JSON.stringify(arg) } catch { payload = String(arg) }
  return channel + '\u0000' + (payload === undefined ? String(arg) : payload)
}
export function timeoutError(channel, timeoutMs) {
  const secs = Math.ceil(timeoutMs / 1000)
  const tail = isWriteChannel(channel)
    ? '；写操作结果未知（后端可能已执行并保存），请等待几秒后刷新状态核对，不要立即重复提交'
    : '（只读查询超时，可稍后重试）'
  return new Error(`IPC ${channel} 超过 ${secs} 秒未响应${tail}`)
}
export async function invokeWithTimeout(invoke, channel, arg, timeoutMs = 20000) {
  if (typeof invoke !== 'function') throw new Error('IPC invoke 不可用')
  if (!Number.isFinite(timeoutMs) || timeoutMs <= 0) throw new Error('IPC timeout 必须是正数')
  const write = isWriteChannel(channel)
  const key = write ? writeKey(channel, arg) : null
  let requestId = null
  if (write) {
    const now = Date.now()
    const prev = pendingWriteIds.get(key)
    if (prev && prev.unknown && now - prev.at < WRITE_RECONCILE_MS) requestId = prev.id
    else requestId = newRequestId()
    pendingWriteIds.set(key, { id: requestId, at: now, unknown: false })
    if (pendingWriteIds.size > 64) {
      for (const [k, v] of pendingWriteIds) {
        if (!v.unknown || now - v.at >= WRITE_RECONCILE_MS) pendingWriteIds.delete(k)
      }
      while (pendingWriteIds.size > 64) pendingWriteIds.delete(pendingWriteIds.keys().next().value)
    }
  }
  let timer
  let timedOut = false
  try {
    const result = await Promise.race([
      Promise.resolve().then(() => invoke(channel, arg, requestId)),
      new Promise((_, reject) => {
        timer = setTimeout(() => { timedOut = true; reject(timeoutError(channel, timeoutMs)) }, timeoutMs)
      })
    ])
    if (write) pendingWriteIds.delete(key)
    return result
  } catch (e) {
    if (write) {
      if (timedOut) pendingWriteIds.set(key, { id: requestId, at: Date.now(), unknown: true })
      else pendingWriteIds.delete(key)
    }
    throw e
  } finally {
    clearTimeout(timer)
  }
}
