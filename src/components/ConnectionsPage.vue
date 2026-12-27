<!-- ConnectionsPage（P2 新增）：只读连接列表 + 关闭单条（敏感操作，后端只许打包界面）。
     数据经 props 传入，状态与轮询在 App.vue；样式用 App.vue 全局 <style> + 本页 scoped 表格 -->
<template>
  <section>
    <div class="search-row">
      <input v-model="search" placeholder="搜索域名 / 进程 / 节点 / 规则">
      <button @click="loadConnections">刷新</button>
      <span class="conn-summary">共 {{ filtered.length }} 条 · 下载 {{ fmtBytes(downloadTotal) }} · 上传 {{ fmtBytes(uploadTotal) }}{{ coreRunning ? '' : ' · 内核未运行' }}</span>
    </div>
    <div class="conn-table-wrap">
      <table class="conn-table">
        <thead><tr><th>目标</th><th>进程</th><th>网络</th><th>出口链</th><th>规则</th><th>下载</th><th>上传</th><th></th></tr></thead>
        <tbody>
          <tr v-for="c in filtered" :key="c.id">
            <td :title="c.host">{{ c.host }}{{ c.destinationPort ? ':' + c.destinationPort : '' }}</td>
            <td>{{ c.process || '' }}</td>
            <td>{{ c.network }}{{ c.type ? ' · ' + c.type : '' }}</td>
            <td :title="(c.chains || []).join(' → ')">{{ (c.chains || []).join(' → ') }}</td>
            <td :title="c.rulePayload">{{ c.rule }}{{ c.rulePayload ? ' · ' + c.rulePayload : '' }}</td>
            <td>{{ fmtBytes(c.download) }}</td>
            <td>{{ fmtBytes(c.upload) }}</td>
            <td><button class="conn-close" title="关闭这条连接" @click="closeConnection(c.id)">关闭</button></td>
          </tr>
          <tr v-if="!filtered.length"><td colspan="8"><small>{{ coreRunning ? '暂无连接（有流量经过内核时这里会显示）。' : '内核未运行，没有连接数据。' }}</small></td></tr>
        </tbody>
      </table>
    </div>
  </section>
</template>
<script setup>
import { computed } from 'vue'
import { fmtBytes } from '../format.js'
const props = defineProps(['connections', 'downloadTotal', 'uploadTotal', 'coreRunning', 'loadConnections', 'closeConnection'])
const search = defineModel('search')
const filtered = computed(() => {
  const q = String(search.value || '').trim().toLowerCase()
  const list = props.connections || []
  if (!q) return list
  return list.filter(c => [c.host, c.process, c.rule, c.rulePayload, ...(c.chains || [])]
    .join(' ').toLowerCase().includes(q))
})
</script>
<style scoped>
.conn-summary{color:#6b7280;font-size:12.5px}
.conn-table-wrap{overflow:auto;max-height:calc(100vh - 190px);margin:6px 8px;border:1px solid #e3e8f2;border-radius:10px;background:#fff}
.conn-table{width:100%;border-collapse:collapse;font-size:12.5px}
.conn-table th,.conn-table td{border-bottom:1px solid #eef1f7;padding:5px 8px;text-align:left;white-space:nowrap;max-width:320px;overflow:hidden;text-overflow:ellipsis}
.conn-table th{position:sticky;top:0;background:#f5f8ff;color:#475569}
.conn-close{color:#dc2626}
</style>
