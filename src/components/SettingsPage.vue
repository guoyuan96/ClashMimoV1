<!-- SettingsPage：模板自 App.vue 原样拆出（布局/文案/颜色/行为不变），状态与逻辑仍在 App.vue，经 props / v-model 传入；样式仍用 App.vue 全局 <style> -->
<template>
      <!-- 设置：照 Clash settings 两列网格，左系统/Clash、右基础/高级，分组标题+行式设置项 -->
      <section class="grid">
        <div>
          <div class="card setting-box">
            <h3>系统设置</h3>
            <p v-if="stateHealth !== 'ready'" class="toggle-error">当前后端配置状态未知，系统代理/TUN及相关配置不会按默认值显示为已关闭；请先重新读取状态。</p>
            <div class="setting-row"><span>系统代理</span><button class="switch" :class="{on:stateHealth === 'ready' && running,pending:proxyBusy}" :disabled="stateHealth !== 'ready'" @click="toggle"><i></i></button></div>
            <div class="setting-row"><span>TUN 模式</span><button class="switch" :class="{on:stateHealth === 'ready' && tun,pending:tunBusy}" :disabled="stateHealth !== 'ready'" @click="toggleTun"><i></i></button></div>
            <p v-if="toggleError" class="toggle-error">{{ toggleError }}</p>
            <div class="setting-row clickable" @click="scanLeftovers"><span>旧版代理残留诊断（只读扫描）</span><span class="chev">仅诊断，不自动清理 <Icon name="chevRight"/></span></div>
            <div v-if="leftoverMsg" class="setting-row"><span>{{ leftoverMsg }}</span></div>
            <template v-if="leftoverChecked && leftoverItems.length">
              <div v-for="it in leftoverItems" :key="it.service" class="setting-row"><span>{{ it.service }}</span><b>{{ (it.protocols || []).join(' / ') }}</b></div>
              <div class="setting-row"><span>确认清理以上服务中仍指向本软件的旧版协议（不碰其他软件写入的值）</span><button @click="cleanLeftovers">确认清理</button></div>
            </template>
            <div class="setting-row"><span>开机自启</span><button v-if="stateHealth === 'ready'" class="switch" :class="{on:autostart}" @click="autostart=!autostart; saveSettings()"><i></i></button><b v-else>状态未知</b></div>
            <div class="setting-row"><span>订阅自动更新</span><select v-if="stateHealth === 'ready'" v-model.number="subAutoUpdateHours" @change="saveSubAuto"><option :value="0">关</option><option :value="6">每 6 小时</option><option :value="12">每 12 小时</option><option :value="24">每 24 小时</option><option :value="72">每 3 天</option><option :value="168">每 7 天</option></select><b v-else>状态未知</b></div>
            <div class="setting-row"><span>终端注入</span><b>{{ stateHealth !== 'ready' ? '状态未知' : running ? '已注入（新开终端走规则）' : '未注入' }}</b></div>
          </div>
          <div class="card setting-box">
            <h3>代理设置</h3>
            <div class="setting-row"><span>代理模式</span>
              <div class="btn-group small">
                <span v-if="stateHealth !== 'ready'">状态未知</span><template v-else><button v-for="m in modeList" :key="m[0]" :class="{contained:mode===m[0]}" @click="setMode(m[0])">{{ m[1] }}</button></template>
              </div></div>
            <div class="setting-row"><span>端口</span>
              <span v-if="stateHealth === 'ready'" class="port-edit"><input type="number" v-model.number="port"><button @click="saveSettings">保存</button></span><b v-else>状态未知</b></div>
            <div class="setting-row clickable" @click="call('geo-update')"><span>校验 GeoData（固定版本）</span><span class="chev"><Icon name="chevRight"/></span></div>
            <div v-if="forcedApps.length" class="setting-row"><span>强制代理应用</span><b>{{ forcedApps.map(x=>x.process).filter((v,i,a)=>a.indexOf(v)===i).join('、') }}</b></div>
            <div class="setting-row"><span>DNS 覆写</span><span v-if="stateHealth === 'ready'" class="port-edit"><input v-model="dnsOverride" placeholder="https://223.5.5.5/dns-query" style="width:220px"><button @click="saveDns">保存</button></span><b v-else>状态未知</b></div>
            <div class="setting-row"><span>IPv6</span><button v-if="stateHealth === 'ready'" class="switch" :class="{on:ipv6}" @click="ipv6=!ipv6; saveDns()"><i></i></button><b v-else>状态未知</b></div>
            <div class="setting-row"><span>日志等级</span><select v-if="stateHealth === 'ready'" v-model="logLevel" @change="saveLogLevel"><option value="debug">debug</option><option value="info">info</option><option value="warning">warning</option><option value="error">error</option></select><b v-else>状态未知</b></div>
            <div class="setting-row clickable" @click="call('open-log-dir')"><span>打开日志目录</span><span class="chev"><Icon name="chevRight"/></span></div>
          </div>
          <div class="card setting-box" @input="markTunDirty" @change="markTunDirty">
            <h3>TUN 设置</h3>
            <div class="setting-row"><span>堆栈 Stack</span><select v-if="stateHealth === 'ready'" v-model="tunSettings.stack"><option value="system">System</option><option value="gvisor">gVisor</option><option value="mixed">Mixed</option><option value="mips">MIPS</option></select><b v-else>状态未知</b></div>
            <div class="setting-row"><span>DNS 模式</span><select v-if="stateHealth === 'ready'" v-model="tunSettings.dnsMode"><option value="auto">Auto</option><option value="disabled">Disabled</option><option value="native">Native</option><option value="hijack">Hijack</option></select><b v-else>状态未知</b></div>
            <div class="setting-row"><span>虚拟网卡名称</span><span v-if="stateHealth === 'ready'" class="port-edit"><input v-model="tunSettings.device" placeholder="utun" style="width:140px"></span><b v-else>状态未知</b></div>
            <div class="setting-row"><span>自动设置全局路由</span><button v-if="stateHealth === 'ready'" class="switch" :class="{on:tunSettings.autoRoute}" @click="tunSettings.autoRoute=!tunSettings.autoRoute; markTunDirty()"><i></i></button><b v-else>状态未知</b></div>
            <div class="setting-row"><span>严格路由</span><button v-if="stateHealth === 'ready'" class="switch" :class="{on:tunSettings.strictRoute}" @click="tunSettings.strictRoute=!tunSettings.strictRoute; markTunDirty()"><i></i></button><b v-else>状态未知</b></div>
            <div class="setting-row"><span>自动选择流量出口接口</span><button v-if="stateHealth === 'ready'" class="switch" :class="{on:tunSettings.autoDetectInterface}" @click="tunSettings.autoDetectInterface=!tunSettings.autoDetectInterface; markTunDirty()"><i></i></button><b v-else>状态未知</b></div>
            <div class="setting-row"><span>DNS 劫持</span><span v-if="stateHealth === 'ready'" class="port-edit"><input v-model="tunSettings.dnsHijack" placeholder="any:53" style="width:140px"></span><b v-else>状态未知</b></div>
            <div class="setting-row"><span>最大传输单元 MTU</span><span v-if="stateHealth === 'ready'" class="port-edit"><input type="number" v-model.number="tunSettings.mtu" style="width:100px"><button @click="saveTunSettings">保存 TUN 设置</button></span><b v-else>状态未知</b></div>
          </div>
        </div>
        <div>
          <div class="card setting-box">
            <h3>内核 / 技术栈</h3>
            <div class="setting-row"><span>软件版本</span><b>v{{ appVersion }}</b></div>
            <div class="setting-row"><span>检查更新</span><span><button :disabled="updateChecking" @click="checkUpdate">{{ updateChecking ? '检查中…' : '检查更新' }}</button><button v-if="updateUrl" @click="openUpdateDownload">打开下载</button></span></div>
            <div v-if="updateMsg" class="setting-row"><span></span><span>{{ updateMsg }}</span></div>
            <div class="setting-row"><span>代理内核</span><b>mihomo {{ version }}</b></div>
            <div class="setting-row"><span>界面</span><b>Tauri 2 + Rust + Vue 3 + Vite 6</b></div>
            <div class="setting-row"><span>打包</span><b>Tauri CLI（V2）</b></div>
            <div class="setting-row"><span>配置解析</span><b>yaml</b></div>
            <div class="setting-row"><span>规则/DNS</span><b>fake-ip · 国内 DoH · GeoIP/GeoSite</b></div>
            <div class="setting-row clickable" @click="openKernelConfig"><span>内核配置文件 config.yaml</span><span class="chev">点开修改 <Icon name="chevRight"/></span></div>
          </div>
          <div class="card setting-box">
            <h3>事务与诊断</h3>
            <div class="setting-row clickable" @click="loadTxStatus"><span>未完成事务状态（只读）</span><span class="chev">{{ txPendingCount ? `${txPendingCount} 条待恢复` : '无未完成事务' }} <Icon name="chevRight"/></span></div>
            <div v-if="txStatusMsg" class="setting-row"><span>{{ txStatusMsg }}</span></div>
            <template v-if="txPendingCount">
              <div v-for="t in txPending" :key="t.id" class="setting-row"><span>{{ t.op }} · {{ t.id }}</span><b>{{ t.status }}{{ t.failedStep ? '（失败步骤：' + t.failedStep + '）' : '' }}</b></div>
              <div class="setting-row"><span>重试只做核对性恢复（关闭/回滚残留、重新应用期望状态），不会重复原写操作</span><button :disabled="diagBusy" @click="retryTx">重试未完成事务</button></div>
            </template>
            <div class="setting-row clickable" @click="runLinkDiag"><span>代理链路诊断（本机实测，不承诺 YouTube 等第三方 CDN）</span><span class="chev"><Icon name="chevRight"/></span></div>
            <div v-if="linkDiagMsg" class="setting-row"><span>{{ linkDiagMsg }}</span></div>
            <template v-if="linkLayers.length">
              <div v-for="l in linkLayers" :key="l.layer" class="setting-row"><span>{{ l.label }}</span><b>{{ l.status }} · {{ l.detail || '' }}</b></div>
            </template>
            <div class="setting-row"><span>节点健康分层（仅当前节点可实测出口；非当前节点标 unverified）</span><span class="port-edit"><input v-model="healthNode" placeholder="节点名" style="width:150px"><button :disabled="diagBusy" @click="checkNodeHealth">检测</button></span></div>
            <div v-if="healthMsg" class="setting-row"><span>{{ healthMsg }}</span></div>
            <template v-if="healthLayers.length">
              <div v-for="l in healthLayers" :key="l.layer" class="setting-row"><span>{{ l.label }}</span><b>{{ l.status }} · {{ l.detail || '' }}</b></div>
            </template>
            <div class="setting-row clickable" @click="loadHelperIntegrity"><span>TUN 特权助手完整性（只读）</span><span class="chev">{{ helperMsg || '检查权限/版本/SHA-256/sudoers' }} <Icon name="chevRight"/></span></div>
            <div v-if="helperSummary" class="setting-row"><span>{{ helperSummary }}</span></div>
            <div class="setting-row clickable" @click="loadGlobalScriptStatus"><span>globalScript 能力说明</span><span class="chev">{{ globalScriptMsg || '查看当前内核是否执行' }} <Icon name="chevRight"/></span></div>
            <div class="setting-row clickable" @click="exportDiagnostics"><span>导出脱敏诊断包（已去除订阅 URL/密钥/邮箱/URL 路径参数）</span><span class="chev"><Icon name="chevRight"/></span></div>
            <div v-if="exportMsg" class="setting-row"><span>{{ exportMsg }}</span></div>
          </div>
          <div class="p-card">
            <div class="p-card-head"><span class="p-head-icon"><Icon name="mode"/></span><h2>端口监听</h2><span class="p-head-spacer"></span><button class="p-link" @click="copyPort">全部复制</button></div>
            <div class="p-port-row"><span><i class="dot-blue"></i>混合端口 Mixed</span><b v-if="stateHealth === 'ready'">{{ port }}<button class="p-copy" title="复制" @click="copyText(String(port))"><Icon name="copy"/></button></b><b v-else>状态未知</b></div>
            <div class="p-port-row"><span><i class="dot-purple"></i>HTTP</span><b v-if="stateHealth === 'ready'">{{ port }}<button class="p-copy" title="复制" @click="copyText(String(port))"><Icon name="copy"/></button></b><b v-else>状态未知</b></div>
            <div class="p-port-row"><span><i class="dot-green"></i>SOCKS5</span><b v-if="stateHealth === 'ready'">{{ port }}<button class="p-copy" title="复制" @click="copyText(String(port))"><Icon name="copy"/></button></b><b v-else>状态未知</b></div>
            <div class="p-port-row"><span><i class="dot-orange"></i>TUN 网卡</span><b>{{ stateHealth !== 'ready' ? '状态未知' : tun ? '已开启' : '未开启' }}</b></div>
            <div class="p-port-foot"><span>监听地址　{{ stateHealth !== 'ready' ? '状态未知' : allowLan ? '0.0.0.0' : '127.0.0.1' }}</span><i>{{ stateHealth !== 'ready' ? '未知' : allowLan ? '局域网' : '仅本机' }}</i></div>
          </div>
        </div>
      </section>
</template>
<script setup>
import { ref } from 'vue'
import Icon from './Icon.vue'
const props = defineProps(['running', 'stateHealth', 'busy', 'proxyBusy', 'tunBusy', 'toggle', 'tun', 'toggleTun', 'toggleError', 'saveSettings', 'modeList', 'mode', 'setMode', 'call', 'forcedApps', 'saveDns', 'saveLogLevel', 'appVersion', 'updateChecking', 'checkUpdate', 'updateUrl', 'openUpdateDownload', 'updateMsg', 'version', 'openKernelConfig', 'copyPort', 'copyText', 'allowLan', 'leftoverItems', 'leftoverChecked', 'leftoverMsg', 'scanLeftovers', 'cleanLeftovers', 'saveTunSettings', 'markTunDirty', 'saveSubAuto'])
const autostart = defineModel('autostart')
const port = defineModel('port')
const dnsOverride = defineModel('dnsOverride')
const ipv6 = defineModel('ipv6')
const logLevel = defineModel('logLevel')
const tunSettings = defineModel('tunSettings')
const subAutoUpdateHours = defineModel('subAutoUpdateHours')
// P0-004/P2-001~005：事务状态与只读诊断入口；诊断不会自动切换节点/修改开关
const diagBusy = ref(false)
const txPendingCount = ref(0), txPending = ref([]), txStatusMsg = ref('')
const linkLayers = ref([]), linkDiagMsg = ref('')
const healthNode = ref(''), healthLayers = ref([]), healthMsg = ref('')
const helperMsg = ref(''), helperSummary = ref(''), globalScriptMsg = ref(''), exportMsg = ref('')
function errText(e) { return String(e?.message || e) }
async function loadTxStatus() {
  try {
    const r = await props.call('tx-status')
    txPending.value = r?.pending || []
    txPendingCount.value = r?.pendingCount || txPending.value.length
    txStatusMsg.value = txPendingCount.value ? `发现 ${txPendingCount.value} 条未完成事务（上次异常退出或补偿未完成）` : '最近事务均已提交或已恢复'
  } catch (e) { txStatusMsg.value = '读取事务状态失败：' + errText(e) }
}
async function retryTx() {
  if (diagBusy.value) return
  diagBusy.value = true
  try {
    const r = await props.call('tx-retry')
    txStatusMsg.value = `重试完成：已恢复 ${(r?.recovered || []).length} 条、失败 ${(r?.failed || []).length} 条、仍待处理 ${r?.pending || 0} 条`
    await loadTxStatus()
  } catch (e) { txStatusMsg.value = '重试失败：' + errText(e) } finally { diagBusy.value = false }
}
async function runLinkDiag() {
  if (diagBusy.value) return
  diagBusy.value = true; linkDiagMsg.value = '诊断中…'; linkLayers.value = []
  try {
    const r = await props.call('link-diag')
    linkLayers.value = r?.layers || []
    linkDiagMsg.value = `链路状态：${r?.status || 'unknown'}（${r?.note || '仅本机实测'}）`
  } catch (e) { linkDiagMsg.value = '诊断失败：' + errText(e) } finally { diagBusy.value = false }
}
async function checkNodeHealth() {
  if (diagBusy.value) return
  const name = String(healthNode.value || '').trim()
  if (!name) { healthMsg.value = '请输入当前订阅中的节点名'; return }
  diagBusy.value = true; healthMsg.value = '检测中…'; healthLayers.value = []
  try {
    const r = await props.call('node-health', name)
    healthLayers.value = r?.layers || []
    healthMsg.value = r?.note || '仅本机实测'
  } catch (e) { healthMsg.value = '检测失败：' + errText(e) } finally { diagBusy.value = false }
}
async function loadHelperIntegrity() {
  try {
    const r = await props.call('helper-integrity')
    helperSummary.value = r?.summary || ''
    helperMsg.value = r?.installed ? (r?.upgradeRequired ? '需要校验/升级' : 'v4 正常') : '未安装'
  } catch (e) { helperMsg.value = '检查失败：' + errText(e) }
}
async function loadGlobalScriptStatus() {
  try {
    const r = await props.call('global-script-status')
    globalScriptMsg.value = r?.supported ? '当前内核支持执行' : '当前 mihomo 不执行（仅保存文本、不生效）'
  } catch (e) { globalScriptMsg.value = '查询失败：' + errText(e) }
}
async function exportDiagnostics() {
  try {
    const r = await props.call('export-diagnostics')
    exportMsg.value = `已导出脱敏诊断包：${r?.path || ''}（${r?.bytes || 0} 字节）`
  } catch (e) { exportMsg.value = '导出失败：' + errText(e) }
}
</script>
