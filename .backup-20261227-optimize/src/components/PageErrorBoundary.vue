<template>
  <section v-if="failed" class="page-failure" role="alert" aria-live="polite">
    <div class="page-failure-title">这个页面暂时无法显示</div>
    <p>故障已限制在当前页面，应用导航和其他功能仍可使用。</p>
    <details>
      <summary>查看错误详情</summary>
      <pre>{{ message }}</pre>
    </details>
    <button type="button" @click="retry">重新加载页面</button>
  </section>
  <slot v-else />
</template>

<script setup>
import { onErrorCaptured, ref, watch } from 'vue'

const props = defineProps({ pageKey: { type: String, required: true } })
const failed = ref(false)
const message = ref('')

watch(() => props.pageKey, () => {
  failed.value = false
  message.value = ''
})

onErrorCaptured((error, _instance, info) => {
  failed.value = true
  message.value = `${info || '组件渲染异常'}：${error?.stack || error?.message || String(error)}`.slice(0, 8000)
  // 记录错误，但阻止继续向 App 根组件传播；不显示阻断全屏的弹窗。
  console.error('[PageErrorBoundary]', props.pageKey, message.value)
  return false
})

function retry() {
  failed.value = false
  message.value = ''
}
</script>

<style scoped>
.page-failure{margin:12px;padding:18px;border:1px solid #e5a3a3;border-radius:12px;background:#fff8f8;color:#572626}
.page-failure-title{font-weight:700;font-size:15px}
.page-failure p{font-size:13px;line-height:1.6}
.page-failure details{margin:10px 0;font-size:12px}
.page-failure pre{max-height:180px;overflow:auto;white-space:pre-wrap;word-break:break-word}
.page-failure button{border:1px solid #b66;border-radius:8px;background:white;padding:7px 14px;cursor:pointer}
</style>
