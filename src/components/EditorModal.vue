<!-- EditorModal：编辑器弹框自 App.vue 原样拆出（布局/文案/行为不变），状态与逻辑仍在 App.vue，经 props / v-model 传入；样式仍用 styles/app.css 全局样式 -->
<template>
<div v-if="editor" class="modal-mask" @click.self="closeEditor(true)"><div class="editor" :class="{max:editorMax}"><div class="editor-head"><b>{{ editorTitle }}</b><span>{{ editorHint }}</span></div><div class="code-wrap"><pre class="line-nos">{{ editorText.split('\n').map((_,i)=>i+1).join('\n') }}</pre><pre class="code-hl" v-html="editor==='traffic-log'?highlightLog(editorText):highlight(editorText)"></pre><textarea v-model="editorText" spellcheck="false" @scroll="syncEditorScroll"></textarea></div><div class="editor-foot"><span><button @click="pasteEditor">粘贴</button><button @click="formatEditor">格式化</button><button v-if="editor==='traffic-log'" @click="openTrafficLog">刷新</button><button @click="editorMax=!editorMax">最大化</button></span><span><button @click="closeEditor(true)">取消</button><button class="contained" @click="saveEditor">保存</button></span></div></div></div>
</template>
<script setup>
const props = defineProps(['editor', 'editorTitle', 'editorHint', 'highlight', 'highlightLog', 'closeEditor', 'pasteEditor', 'formatEditor', 'openTrafficLog', 'saveEditor', 'syncEditorScroll'])
const editorText = defineModel('editorText', { type: String, default: '' })
const editorMax = defineModel('editorMax', { type: Boolean, default: false })
</script>
