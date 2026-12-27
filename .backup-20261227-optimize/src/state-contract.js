/** Validate the minimum trustworthy fields required before presenting backend state as observed fact. */
export function validateStateSnapshot(snapshot) {
  if (!snapshot || typeof snapshot !== 'object' || Array.isArray(snapshot)) {
    throw new Error('state 接口返回不是对象')
  }
  const required = [['running', 'boolean'], ['coreRunning', 'boolean'], ['tun', 'boolean'], ['subscriptions', 'array'], ['mode', 'string'], ['port', 'number']]
  for (const [key, type] of required) {
    const valid = type === 'array' ? Array.isArray(snapshot[key]) : typeof snapshot[key] === type
    if (!valid) throw new Error(`state 接口字段 ${key} 缺失或类型错误`)
  }
  if (!Number.isInteger(snapshot.port) || snapshot.port < 1 || snapshot.port > 65535) {
    throw new Error('state 接口 port 超出有效范围')
  }
  return snapshot
}
