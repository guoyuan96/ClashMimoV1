// 格式化工具（P2 前端拆分：自 App.vue 原样抽出，行为不变，可单测）
export const fmtGB = n => (n ? String(parseFloat((n / 1024 ** 3).toFixed(2))) : '0') + 'GB'
export const fmtExpire = v => { if (!v) return ''; const d = new Date(v); return isNaN(d) ? String(v).slice(0, 10) : d.toISOString().slice(0, 10) }
export const pct = s => s && s.total ? Math.min(100, Math.round(s.used / s.total * 100)) : 0
export const fmtBytes = n => {
  const v = Number(n) || 0
  if (v < 1024) return v + ' B'
  if (v < 1024 ** 2) return (v / 1024).toFixed(1) + ' KB'
  if (v < 1024 ** 3) return (v / 1024 ** 2).toFixed(2) + ' MB'
  return (v / 1024 ** 3).toFixed(2) + ' GB'
}
