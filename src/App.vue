<template>
<div class="layout p-layout" :class="{closing:closingWindow}">
  <div class="p-shell">
  <aside class="p-aside">
    <div class="p-brand"><span class="p-brand-icon" aria-hidden="true"><img :src="catIcon" alt=""/></span><span class="p-brand-text"><b>ClashMimoV1</b></span></div>
    <nav>
      <button v-for="m in menus" :key="m.id" :class="{active:page===m.id}" @click="page=m.id; msg=''; refresh()">
        <span class="menu-icon"><Icon :name="m.icon"/></span><span class="menu-text">{{ m.name }}</span><span v-if="m.id==='sub' && subs.length" class="menu-badge">{{ subs.length }}</span>
      </button>
    </nav>
  </aside>

  <main>
    <header v-if="page!=='home'" class="page-head">
      <h1>{{ pageTitle }}</h1>
      <div class="head-actions">
        <template v-if="page==='proxy'">
          <div class="btn-group">
            <button v-for="m in modeList" :key="m[0]" :disabled="stateHealth !== 'ready'" :class="{contained:stateHealth === 'ready' && mode===m[0]}" @click="setMode(m[0])">{{ m[1] }}</button>
          </div>
          <button :disabled="testing.size>0" @click="testDelay('全部')">{{ testing.size ? 'test…' : '全部延迟测试' }}</button>
        </template>
        <template v-else-if="page==='sub'">
          <button class="head-icon" title="全局扩展覆写配置" @click="openEditor('merge')"><Icon name="layers"/></button><button class="head-icon" :disabled="busy || !subs.length" title="全部更新" @click="refreshAllSubs"><svg class="refresh-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 12a9 9 0 1 1-2.64-6.36"/><path d="M21 3v6h-6"/></svg></button><button class="head-icon" title="新建" @click="showName=!showName"><Icon name="plus"/></button>
        </template>
      </div>
    </header>

<div v-if="stateHealth === 'error'" class="state-health-banner" role="status" aria-live="polite">
  <div><b>应用状态暂时不可用</b><span>{{ stateHealthMessage + '。当前开关状态未知，不会把默认值当作真实状态。' }}</span></div>
  <button type="button" @click="refresh().catch(() => {})">重新读取</button>
</div>
<div class="page-body">

<PageErrorBoundary v-if="page==='home'" page-key="home"><HomePage v-model:auto-menu-open="autoMenuOpen" :running="running" :state-health="stateHealth" :switching="switching" :core-uptime="coreUptime" :busy="busy" :proxy-busy="proxyBusy" :tun-busy="tunBusy" :test-current-node="testCurrentNode" :tun="tun" :flag-text="flagText" :current-node="currentNode" :display-node="displayNode" :clean-node-name="cleanNodeName" :testing="testing" :delay-class="delayClass" :delay-ms="delayMs" :node-detail="nodeDetail" :node-types="nodeTypes" :auto-select-nodes="autoSelectNodes" :pick-auto-node="pickAutoNode" :node-label="nodeLabel" :delays="delays" :home-fastest-nodes="homeFastestNodes" :ip-loading="ipLoading" :load-ip-info="loadIpInfo" :copy-text="copyText" :ip-info="ipInfo" :ip-error="ipError" :ip-info-stale="ipInfoStale" :ip-info-at="ipInfoAt" :ip-place-cn="ipPlaceCn" :toggle="toggle" :toggle-tun="toggleTun" :toggle-error="toggleError" :proxy-other="proxyOther" :active-service="activeService" :proxy-owner="proxyOwner" :proxy-state="proxyState" :proxy-error="proxyError" :external-released="externalReleased" :manual-required="manualRequired" :mode-tiles="modeTiles" :mode="mode" :set-mode="setMode" :core-running="coreRunning" :version="version" :rules-info="rulesInfo" :open-kernel-config="openKernelConfig"/></PageErrorBoundary>

<div class="card" v-if="false">
          <div class="card-head"><span class="icon-box green"><Icon name="wifi"/></span><h2>Wi-Fi 硬件</h2>
            <button class="icon-btn" title="刷新硬件信息" @click="loadNetwork(true)"><svg class="refresh-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 12a9 9 0 1 1-2.64-6.36"/><path d="M21 3v6h-6"/></svg></button></div>
          <div class="card-body">
            <template v-if="wifi?.ok">
              <div class="kv"><span>网络</span><b>{{ wifi.ssid || '' }}{{ wifi.phy ? ' · ' + wifi.phy : '' }}</b></div>
              <div class="kv"><span>频段 / 频宽 / 信道</span><b>{{ [wifi.band, wifi.width, wifi.channel ? '信道 ' + wifi.channel : ''].filter(Boolean).join(' · ') }}</b></div>
              <div class="kv"><span>信号 / 噪音</span><b>{{ wifi.signal ?? '' }}{{ wifi.noise!=null ? ' / ' + wifi.noise : '' }} dBm</b></div>
              <div class="kv"><span>协商速率</span><b>{{ wifi.rate ? wifi.rate + ' Mbps' : '' }}</b></div>
            </template>
            <small v-else>{{ wifi?.err || '读取中…' }}</small>
          </div>
        </div>

        <div class="card" v-if="false">
          <div class="card-head"><span class="icon-box green"><Icon name="ethernet"/></span><h2>有线网卡（2.5G）</h2>
            <button class="icon-btn" title="刷新硬件信息" @click="loadNetwork(true)"><svg class="refresh-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 12a9 9 0 1 1-2.64-6.36"/><path d="M21 3v6h-6"/></svg></button></div>
          <div class="card-body">
            <template v-if="eth">
              <div class="kv"><span>网卡</span><b>{{ [eth.vendor, eth.product].filter(Boolean).join(' ') || eth.name || '' }} · {{ eth.active ? '已插线' : '未插线' }}</b></div>
              <div class="kv"><span>协商速率</span><b>{{ eth.active ? (eth.media || eth.subtype || '') : '未插线' }}</b></div>
              <div class="kv"><span>IP</span><b>{{ eth.ip || '' }}</b></div>
            </template>
            <small v-else>没读到有线网卡信息，点刷新再看。</small>
          </div>
        </div>
<PageErrorBoundary v-if="page==='proxy'" page-key="proxy"><NodesPage v-model:node-search="nodeSearch" :protocols="protocols" :sub-protocol-kinds="subProtocolKinds" :sub-protocol-counts="subProtocolCounts" :current-protocol="currentProtocol" :copy-protocol="copyProtocol" :copied-proto="copiedProto" :page-hidden="pageHidden" :proxy-groups="proxyGroups" :collapsed="collapsed" :usable-count="usableCount" :group-hidden="groupHidden" :display-node="displayNode" :node-label="nodeLabel" :delays="delays" :testing="testing" :test-delay="testDelay" :visible-nodes="visibleNodes" :is-active-node="isActiveNode" :select="select" :node-types="nodeTypes" :eff-delay="effDelay" :delay-class="delayClass"/></PageErrorBoundary>

<PageErrorBoundary v-if="page==='sub'" page-key="sub"><SubscriptionsPage v-model:sub-url="subUrl" v-model:sub-name="subName" v-model:show-name="showName" v-model:drag-idx="dragIdx" v-model:sub-menu="subMenu" v-model:rename-sub="renameSub" v-model:rename-text="renameText" :busy="busy" :paste-sub="pasteSub" :import-sub="importSub" :today-down-text="todayDownText" :yesterday-down-text="yesterdayDownText" :hour-down-text="hourDownText" :down-total-text="downTotalText" :down-area-points="downAreaPoints" :down-line-points="downLinePoints" :down-peak-m-bs="downPeakMBs" :down-half-m-bs="downHalfMBs" :down-speed-class="downSpeedClass" :down-m-bs="downMBs" :traffic-log-path="trafficLogPath" :traffic-log-size-text="trafficLogSizeText" :traffic-log-time-text="trafficLogTimeText" :open-traffic-log="openTrafficLog" :now-text="nowText" :subs="subs" :current-sub-id="currentSubId" :drop-sub="dropSub" :sub-action="subAction" :open-sub-menu="openSubMenu" :fmt-types="fmtTypes" :sub-urls="subUrls" :fmt-g-b="fmtGB" :fmt-expire="fmtExpire" :pct="pct" :ctx-action="ctxAction" :ctx-rename="ctxRename" :ctx-nodes="ctxNodes" :ctx-edit-profile="ctxEditProfile" :ctx-copy-url="ctxCopyUrl" :save-rename="saveRename"/></PageErrorBoundary>

<PageErrorBoundary v-if="page==='settings'" page-key="settings"><SettingsPage v-model:autostart="autostart" v-model:port="port" v-model:dns-override="dnsOverride" v-model:ipv6="ipv6" v-model:log-level="logLevel" :running="running" :state-health="stateHealth" :busy="busy" :proxy-busy="proxyBusy" :tun-busy="tunBusy" :toggle="toggle" :tun="tun" :toggle-tun="toggleTun" :toggle-error="toggleError" :save-settings="saveSettings" :mode-list="modeList" :mode="mode" :set-mode="setMode" :call="call" :forced-apps="forcedApps" :save-dns="saveDns" :save-log-level="saveLogLevel" :app-version="appVersion" :update-checking="updateChecking" :check-update="checkUpdate" :update-url="updateUrl" :open-update-download="openUpdateDownload" :update-msg="updateMsg" :version="version" :open-kernel-config="openKernelConfig" :copy-port="copyPort" :copy-text="copyText" :allow-lan="allowLan" v-model:tun-settings="tunSettings" v-model:sub-auto-update-hours="subAutoUpdateHours" :save-sub-auto="saveSubAuto" :save-tun-settings="saveTunSettings" :mark-tun-dirty="markTunDirty" :leftover-items="leftoverItems" :leftover-checked="leftoverChecked" :leftover-msg="leftoverMsg" :scan-leftovers="scanLeftovers" :clean-leftovers="cleanLeftovers"/></PageErrorBoundary>

<PageErrorBoundary v-if="page==='rules'" page-key="rules"><RulesPage v-model:rule-search="ruleSearch" v-model:rule-regex="ruleRegex" v-model:rule-case="ruleCase" v-model:new-rule="newRule" :rules-info="rulesInfo" :filtered-rules="filteredRules" :add-rule="addRule" :del-rule="delRule" :restore-rules="restoreRules"/></PageErrorBoundary>

<PageErrorBoundary v-if="page==='connections'" page-key="connections"><ConnectionsPage v-model:search="connSearch" :connections="connections" :download-total="connDownTotal" :upload-total="connUpTotal" :core-running="coreRunning" :load-connections="loadConnections" :close-connection="closeConnection"/></PageErrorBoundary>

<PageErrorBoundary v-if="page==='logs'" page-key="logs"><LogsPage v-model:log-filter="logFilter" v-model:log-search="logSearch" v-model:log-regex="logRegex" v-model:log-case="logCase" v-model:log-paused="logPaused" v-model:log-desc="logDesc" :clear-logs="clearLogs" :load-logs="loadLogs" :paths="paths" :traffic-log-path="trafficLogPath" :log-counts="logCounts" :filtered-logs="filteredLogs"/></PageErrorBoundary>

    </div>
        <EditorModal v-if="editor" v-model:editor-text="editorText" v-model:editor-max="editorMax" :editor="editor" :editor-title="editorTitle" :editor-hint="editorHint" :highlight="highlight" :highlight-log="highlightLog" :close-editor="closeEditor" :paste-editor="pasteEditor" :format-editor="formatEditor" :open-traffic-log="openTrafficLog" :save-editor="saveEditor" :sync-editor-scroll="syncEditorScroll"/>
  </main>
  </div>
</div>
</template>
<script setup>
import { ref, computed, onMounted, onUnmounted, watch } from 'vue'
import catIcon from './cat.png'
import Icon from './components/Icon.vue'
import PageErrorBoundary from './components/PageErrorBoundary.vue'
import HomePage from './components/HomePage.vue'
import NodesPage from './components/NodesPage.vue'
import SubscriptionsPage from './components/SubscriptionsPage.vue'
import RulesPage from './components/RulesPage.vue'
import LogsPage from './components/LogsPage.vue'
import ConnectionsPage from './components/ConnectionsPage.vue'
import { fmtGB, fmtExpire, pct } from './format.js'
import SettingsPage from './components/SettingsPage.vue'
import EditorModal from './components/EditorModal.vue'
import { APP_VERSION, checkForUpdate } from './update-check.js'
import { isTimeoutHidden, isSlowHidden, hiddenStats, hiddenSummary, allHiddenReason, mergeDelayResults, nextTimeoutCounts, testedFromResults } from './node-visibility.js'
import { validateStateSnapshot } from './state-contract.js'
import { invokeWithTimeout } from './ipc-client.js'
const appVersion = APP_VERSION
const updateChecking = ref(false), updateMsg = ref(''), updateUrl = ref('')
async function checkUpdate() {
  if (updateChecking.value) return
  updateChecking.value = true; updateMsg.value = '正在检查更新…'; updateUrl.value = ''
  try { const r = await checkForUpdate('VueClashMimoV1'); updateMsg.value = r.message; updateUrl.value = r.status === 'available' ? r.url : '' }
  catch (e) { updateMsg.value = String(e?.message || e) }
  finally { updateChecking.value = false }
}
function openUpdateDownload() { if (updateUrl.value) window.open(updateUrl.value, '_blank') }

// 小图标组件与 ICON_PATHS 已拆到 components/Icon.vue（原样搬移）；六页模板拆到 components/*Page.vue，编辑器弹框拆到 components/EditorModal.vue，全局样式拆到 styles/app.css（<style src> 原位置加载、顺序不变）；状态与逻辑仍在本文件作状态中枢，行为不变
const menus = [{id:'home',name:'首页',icon:'home'},{id:'proxy',name:'节点',icon:'nodes'},{id:'sub',name:'订阅',icon:'sub'},{id:'rules',name:'规则',icon:'rules'},{id:'connections',name:'连接',icon:'globe'},{id:'logs',name:'日志',icon:'logs'},{id:'settings',name:'设置',icon:'settings'}]
const modeTiles = [['rule','规则'],['global','全局'],['direct','直连']]
const modeList = [['rule','规则'],['global','全局'],['direct','直连']]
const subUrls = ref({})
const page = ref('home'), running = ref(false), coreRunning = ref(false), coreStartedAt = ref(0), nowTick = ref(Date.now()), busy = ref(false), proxyBusy = ref(false), tunBusy = ref(false), switching = ref(false), closingWindow = ref(false)
// 后端状态尚未确认时，false 只是安全占位，不代表代理/TUN 实际关闭。
const stateHealth = ref('loading'), stateHealthMessage = ref('')
const msg = ref(''), err = ref(''), toggleError = ref('') // 开关失败专用可见提示：显示在系统代理/TUN 开关下方，成功或再点即清
const proxyOther = ref('') // 主用服务系统代理被其他代理软件（如 Clash Verge）占用时的描述，界面提示互斥未抢占
// 2026-12-25 互斥规范：这些字段全部来自后端 state，前端只展示、不自行判断代理所有权/互斥
const activeService = ref(''), proxyOwner = ref('unknown'), proxyState = ref('off'), proxyError = ref(''), externalReleased = ref(false), manualRequired = ref(false)
// 旧版代理残留独立诊断/清理：先只读扫描并展示，用户确认后才清理（日常开关流程不扫描其他服务）
const leftoverItems = ref([]), leftoverChecked = ref(false), leftoverMsg = ref('')
async function scanLeftovers() { leftoverMsg.value=''; try { const r = await call('proxy-leftovers'); leftoverItems.value = r.items || []; leftoverChecked.value = true; leftoverMsg.value = leftoverItems.value.length ? `发现 ${leftoverItems.value.length} 个服务仍有本软件旧版代理残留（不在当前租约内，日常开关不会动它们）` : '未发现旧版代理残留' } catch(e) { leftoverMsg.value='检测失败：' + String(e?.message||e) } }
async function cleanLeftovers() { if (!leftoverItems.value.length) return; try { const r = await call('cleanup-proxy-leftovers', { services: leftoverItems.value.map(x => x.service) }); const done = r.cleaned?.length || 0; await scanLeftovers(); const rest = leftoverItems.value.length; leftoverMsg.value = `已按确认清理 ${done} 个服务的旧版残留` + (rest ? `；仍有 ${rest} 个服务残留，请查看原因` : '') } catch(e) { leftoverMsg.value='清理失败：' + String(e?.message||e) } }
// 红色错误提示框已删除：所有 err 只写 error.log（后端 pushLog level=error 追加），界面不显示、不闪
let lastErrLogged='', lastErrLoggedAt=0
function logErr(v){ const m=String(v||'').trim(); if(!m||(m===lastErrLogged&&Date.now()-lastErrLoggedAt<60000))return; lastErrLogged=m; lastErrLoggedAt=Date.now(); try{ apiInvoke('client-error', m).catch(()=>{}) }catch{} }
watch(err, v=>logErr(v))
const mode = ref('rule'), sub = ref(null), subs = ref([]), currentSubId = ref(null), subUrl = ref(''), subName = ref(''), showName = ref(false)
const groups = ref([]), delays = ref({})
const collapsed = ref({})
// 延迟测试中间态：点测试先全部显示 test… 动画，至少 1 秒后才更新真实延迟，避免点了像没反应
const testing = ref(new Set())
// Timeout 计数（持久化）：只要测出连不通（1 次）节点页就直接不显示，不等 3 次、没有折叠栏；手动全部/分组延迟测试时才临时显示一起测，测通回来、仍连不通继续隐藏
const timeoutCounts = ref((() => { try { return JSON.parse(localStorage.getItem('vueclashmimo-gptv1-timeoutCounts') || '{}') } catch { return {} } })())
// 隐藏条件（2026-12-21 用户纠正）：只有系统代理/TUN 开启、且本轮测速后，Timeout/>500ms 慢节点才隐藏；
// 代理关闭时全部节点显示不隐藏（哪怕历史 Timeout/慢）；开代理后自动测速，测完才隐藏。
// 规则在 node-visibility.js（可单测）；隐藏了多少必须在节点页显示出来，全藏时显示原因，不能一片空白让人以为没订阅。
const testedNodes = ref(new Set()) // 本轮真测过（拿到数字结果）的节点；代理开关切换时清空，重新测完才许隐藏
const visibilityCtx = () => ({ hidingEnabled: running.value || tun.value, tested: testedNodes.value, currentNode: currentNode.value, chain: currentGroupChain.value, testing: testing.value, delays: delays.value, timeoutCounts: timeoutCounts.value, effDelay })
const isTimeoutNode = n => isTimeoutHidden(n, visibilityCtx())
const isFolded = n => isSlowHidden(n, visibilityCtx()) // >500ms 慢节点同上，代理开+测过才隐藏
function recordDelayResults(d) { testedNodes.value = testedFromResults(testedNodes.value, d); const c = nextTimeoutCounts(timeoutCounts.value, d); timeoutCounts.value = c; try { localStorage.setItem('vueclashmimo-gptv1-timeoutCounts', JSON.stringify(c)) } catch (e) { console.warn('Timeout 计数存 localStorage 失败（不影响本次显示）', e) } }
const wifi = ref(null), ethernet = ref([])
const eth = computed(() => ethernet.value[0] || null)
const subAutoUpdateHours = ref(24)
async function saveSubAuto(){ if(stateHealth.value!=='ready') return; try { await call('settings',{subAutoUpdateHours:subAutoUpdateHours.value}); msg.value = subAutoUpdateHours.value ? `订阅自动更新已设为每 ${subAutoUpdateHours.value} 小时` : '订阅自动更新已关闭' } catch { await refresh().catch(()=>{}) } }
const port = ref(47617), autostart = ref(false), tun = ref(false), version = ref(''), delayMs = ref(0), forcedApps = ref([])
const ipInfo = ref(null), ipInfoAt = ref(''), ipLoading = ref(false), ipError = ref(''), ipInfoStale = ref(false), copiedProto = ref('')
// 代理 IP 只显示 IPv4（强制 IPv4 查询，不要 IPv6）+ 英文城市国家 + 中文翻译 + 服务商（不显示时区/本地IP）
const PLACE_CN = {'Los Angeles':'洛杉矶','San Jose':'圣何塞','San Francisco':'旧金山','Seattle':'西雅图','New York':'纽约','Chicago':'芝加哥','Dallas':'达拉斯','Phoenix':'凤凰城','Denver':'丹佛','Miami':'迈阿密','Atlanta':'亚特兰大','Houston':'休斯敦','Portland':'波特兰','Las Vegas':'拉斯维加斯','Salt Lake City':'盐湖城','Kansas City':'堪萨斯城','Ashburn':'阿什本','Toronto':'多伦多','Vancouver':'温哥华','London':'伦敦','Frankfurt':'法兰克福','Amsterdam':'阿姆斯特丹','Paris':'巴黎','Tokyo':'东京','Osaka':'大阪','Singapore':'新加坡','Hong Kong':'香港','Taipei':'台北','Seoul':'首尔','Sydney':'悉尼','Mumbai':'孟买','Bangkok':'曼谷','Kuala Lumpur':'吉隆坡','Jakarta':'雅加达','Manila':'马尼拉','Hanoi':'河内','Ho Chi Minh City':'胡志明市','United States':'美国','Canada':'加拿大','United Kingdom':'英国','Germany':'德国','Netherlands':'荷兰','France':'法国','Japan':'日本','South Korea':'韩国','Korea':'韩国','Australia':'澳大利亚','India':'印度','Thailand':'泰国','Malaysia':'马来西亚','Indonesia':'印度尼西亚','Philippines':'菲律宾','Vietnam':'越南','Taiwan':'台湾','China':'中国'}
const ipPlaceCn = computed(() => [PLACE_CN[ipInfo.value?.city], PLACE_CN[ipInfo.value?.country]].filter(Boolean).join('，'))
let ipSeq = 0, lastNodeForIp = '', lastIpQueriedNode = '', ipInfoNode = '', ipRetryAt = 0, nodeTypes = ref({}), rulesInfo = ref(null), newRule = ref(''), logList = ref([]), logCounts = ref({}), logFilter = ref('all'), logLevel = ref('warning')
// 代理IP缓存（节点+结果）存 localStorage：热更新重挂载时同节点直接恢复显示，不再查一遍（多次热更新连着查看起来像定时刷新）
let ipCache = null; try { ipCache = JSON.parse(localStorage.getItem('vueclashmimo-gptv1-ip-cache') || 'null') } catch {}
const editor=ref(''),editorText=ref(''),editorMax=ref(false),editorSubId=ref(null)
const editorTitle=computed(()=>({merge:'全局扩展覆写配置',script:'全局扩展脚本',kernel:'内核配置文件 config.yaml',profile:'订阅配置文件','traffic-log':'traffic.log'}[editor.value]||''))
const editorHint=computed(()=>({merge:'对所有订阅生效',script:'当前 mihomo 内核不执行 globalScript：仅保存文本、不写入配置、不生效',kernel:'只显示基础设施项；节点/分组/规则由订阅生成，不在此显示',profile:'保存后热更新内核','traffic-log':trafficLogPath.value}[editor.value]||''))
const subMenu=ref(null),renameSub=ref(null),renameText=ref('')
function openSubMenu(e,s){ subMenu.value={x:Math.min(e.clientX,innerWidth-220),y:Math.min(e.clientY,innerHeight-300),s} }
async function ctxAction(ch){ const id=subMenu.value.s.id; subMenu.value=null; await subAction(ch,id) }
function ctxRename(){ renameSub.value=subMenu.value.s; renameText.value=subMenu.value.s.name; subMenu.value=null }
async function saveRename(){ const id=renameSub.value.id; renameSub.value=null; busy.value=true; try{ await call('rename-sub',{id,name:renameText.value.trim()}); await refresh() }catch{} busy.value=false }
function ctxNodes(){ const name=subMenu.value.s.name; subMenu.value=null; nodeSearch.value=''; collapsed.value={...collapsed.value,[name]:false}; page.value='proxy'; refresh() }
async function ctxEditProfile(){ const s=subMenu.value.s; subMenu.value=null; try { editorSubId.value=s.id; editorText.value=await call('get-sub-profile',s.id)||''; editor.value='profile' } catch {} }
async function ctxCopyUrl(){ const id=subMenu.value.s.id; subMenu.value=null; try { const url=await call('get-sub-url',id); await copyText(url) } catch {} }
function closeEditor(clearMsg){ editor.value=''; editorText.value=''; editorSubId.value=null; editorMax.value=false; if(clearMsg) msg.value='' } // 取消/关闭即清文本，配置内容不留在页面内存里
async function openKernelConfig(){ try { editorText.value=await call('get-kernel-config')||''; editor.value='kernel' } catch {} }
async function openEditor(k){try{editorText.value=await call('get-global-extend',k)||'';editor.value=k}catch{}}
async function saveEditor(){ if(editor.value==='traffic-log'){ try{ const r=await call('save-traffic-log',editorText.value); if(Number.isFinite(r?.size)) trafficLogSize.value=r.size; msg.value='traffic.log 已保存' }catch(e){ err.value='保存日志失败：'+(e.message||e); return } } else { try { if(editor.value==='kernel') await call('save-kernel-config',editorText.value); else if(editor.value==='profile') await call('save-sub-profile',{id:editorSubId.value,text:editorText.value}); else await call('save-global-extend',{kind:editor.value,text:editorText.value}) } catch { return } } closeEditor(); await refresh().catch(()=>{}) }
async function pasteEditor(){try{editorText.value=await apiInvoke('read-clipboard')}catch(e){err.value='粘贴失败：剪贴板读不到，用 Cmd+V 手动粘贴'}}
function formatEditor(){editorText.value=editorText.value.split('\n').map(x=>x.trimEnd()).join('\n')}
const highlight=t=>t.replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/^([A-Za-z0-9_-]+)(:)/gm,'<b class=hl-key>$1</b>$2').replace(/(#.*)$/gm,'<i class=hl-com>$1</i>')
// 日志高亮（类 Markdown/代码编辑器）：日期时间、[标签]、流量数字+单位、关键词分色；先转义再上色，日志内容不进 DOM 解析
const highlightLog=t=>String(t||'').replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/(\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}(?::\d{2})?|\[[^\]]+\]|\d+(?:\.\d+)?\s*(?:TB|GB|MB|KB|B)\b|全天下载流量|下载流量|流量统计)/g,m=>/^\d{4}-/.test(m)?'<span class=hl-date>'+m+'</span>':m.startsWith('[')?'<span class=hl-tag>'+m+'</span>':/\d/.test(m)?'<span class=hl-num>'+m+'</span>':'<span class=hl-kw>'+m+'</span>')
function syncEditorScroll(e){ const w=e.target.parentElement; if(!w) return; const hl=w.querySelector('.code-hl'), nos=w.querySelector('.line-nos'); if(hl) hl.style.transform='translate('+(-e.target.scrollLeft)+'px,'+(-e.target.scrollTop)+'px)'; if(nos) nos.style.transform='translateY('+(-e.target.scrollTop)+'px)' }
const nodeSearch=ref('')
const effDelay=n=>{ if(delays.value[n]) return delays.value[n]; const g=groups.value.find(x=>x.name===n); if(!g) return 0; if(g.now && delays.value[g.now]) return delays.value[g.now]; const a=(g.all||[]).map(x=>delays.value[x]).filter(Boolean); return a.length?Math.min(...a):0 }
const filteredNodes=g=>{let a=[...(g.all||[])];const q=nodeSearch.value.trim().toLowerCase();const dm=new Map(a.map(n=>[n,effDelay(n)]));if(q){const m=q.match(/delay<([0-9]+)/);a=a.filter(n=>m?(dm.get(n)&&dm.get(n)<+m[1]):displayNode(n).toLowerCase().includes(q))}const nm=new Map(a.map(n=>[n,displayNode(n)]));a.sort((x,y)=>((dm.get(x)||1e9)-(dm.get(y)||1e9))||nm.get(x).localeCompare(nm.get(y)));return a}
// 模板里 visibleNodes/usableCount 每组被调多次，computed 一次算好整表，渲染只查表
const visibleByGroup = computed(() => { const m = {}; for (const g of groups.value) m[g.name] = filteredNodes(g).filter(n => !isFolded(n) && !isTimeoutNode(n)); return m })
const visibleNodes = g => visibleByGroup.value[g.name] || []
const usableCount = g => visibleNodes(g).length
// 已隐藏账目：每组 + 全页（去重），visible+Timeout+慢=总数；节点页搜索行/分组头显示，全藏显示原因
const hiddenByGroup = computed(() => { const m = {}; const ctx = visibilityCtx(); for (const g of groups.value) m[g.name] = hiddenStats(filteredNodes(g), ctx); return m })
const groupHidden = g => hiddenByGroup.value[g.name] || { total: 0, visible: 0, timeout: 0, slow: 0, hidden: 0, allHidden: false }
const pageHidden = computed(() => hiddenStats(proxyGroups.value.flatMap(g => filteredNodes(g)), visibilityCtx()))
const ruleSearch = ref(''), ruleRegex = ref(false), ruleCase = ref(false)
const dnsOverride=ref(''),ipv6=ref(false);
const tunSettings=ref({stack:'mixed',dnsMode:'hijack',device:'utun',autoRoute:true,strictRoute:false,autoDetectInterface:true,dnsHijack:'any:53',mtu:1500}); let tunSettingsDirty=false; function markTunDirty(){ tunSettingsDirty=true } async function saveTunSettings(){ if(stateHealth.value!=='ready'){ toggleError.value='应用状态尚未确认，暂不能保存 TUN 设置'; return } try { await call('settings',{tunSettings:tunSettings.value}); tunSettingsDirty=false; msg.value='TUN 设置已保存并热更新（TUN 开着时自动生效）' } catch { await refresh().catch(()=>{}) } } async function saveDns(){ if(stateHealth.value!=='ready'){ toggleError.value='应用状态尚未确认，暂不能保存依赖当前配置的设置'; return } try { await call('settings',{dnsOverride:dnsOverride.value,ipv6:ipv6.value}); msg.value='DNS/IPv6 已保存并热更新' } catch { await refresh().catch(()=>{}) } }
const logSearch = ref(''), logRegex = ref(false), logCase = ref(false), logPaused = ref(false), logDesc = ref(true), logClearedAt = ref(0)
function makeMatcher(text, useRegex, caseSensitive) {
  if (!text) return { fn: () => true, err: '' }
  if (useRegex) { try { const re = new RegExp(text, caseSensitive ? '' : 'i'); return { fn: v => re.test(v), err: '' } } catch (e) { return { fn: () => false, err: '正则写错了：' + e.message } } }
  const needle = caseSensitive ? text : text.toLowerCase()
  return { fn: v => (caseSensitive ? v : v.toLowerCase()).includes(needle), err: '' }
}
const ruleMatcher = computed(() => makeMatcher(ruleSearch.value, ruleRegex.value, ruleCase.value))
const ruleSearchErr = computed(() => ruleMatcher.value.err)
const filteredRules = computed(() => (rulesInfo.value?.rules || []).filter(r => ruleMatcher.value.fn(r.rule + ' ' + r.source)))
const logMatcher = computed(() => makeMatcher(logSearch.value, logRegex.value, logCase.value))
const logSearchErr = computed(() => logMatcher.value.err)
const filteredLogs = computed(() => {
  let list = logList.value.slice(logClearedAt.value)
  if (logFilter.value !== 'all') list = list.filter(l => l.level === logFilter.value)
  list = list.filter(l => logMatcher.value.fn(l.level + ' ' + l.line))
  return logDesc.value ? [...list].reverse() : list
})
const proxyGroupNow = computed(() => groups.value.find(x=>x.name==='PROXY')?.now || '')
const switchGroups = computed(() => groups.value.find(x=>x.name==='PROXY')?.all || [])
const proxyGroups = computed(() => groups.value.filter(g => switchGroups.value.includes(g.name)))
const allNodes = computed(() => [...new Set(groups.value.filter(g=>switchGroups.value.includes(g.name)).flatMap(g=>(g.all||[]).filter(n=>!smartGroups.includes(n) && !isFolded(n) && !isTimeoutNode(n))))].map(n=>[n,displayNode(n)]).sort((x,y)=>((delays.value[x[0]]||1e9)-(delays.value[y[0]]||1e9))||x[1].localeCompare(y[1])).map(x=>x[0]))
// 美国节点判定与主进程 isUSNode 同一套（节点名认地区，不用出口 IP）
function isHKNode(n){ return /香港|🇭🇰|Hong ?Kong|\bHK\b/i.test(String(n || '').replace(/^\[[^\]]+\]\s*/, '')) }
function isUSNode(n){ return /美国|🇺🇸|洛杉矶|纽约|硅谷|西雅图|芝加哥|达拉斯|凤凰城|圣何塞|波特兰|丹佛|亚特兰大|迈阿密|United States|\bUSA\b|\bUS\b|Los Angeles|New York|Seattle|Chicago|Dallas|San Jose|Phoenix|Portland|Denver|Atlanta|Miami|Ashburn/i.test(String(n || '').replace(/^\[[^\]]+\]\s*/, '')) }
// 最快 5 个必须含 1 个美国节点：美国 AI 工具要用美国 IP，纯按延迟取前五全是香港/日本时打不开。
// 前五里没有美国时，拿延迟最低的美国节点（没测过速的美国节点也算，标「未测」）顶掉第 5 个；订阅里真没有美国节点才不硬凑。
function fastestFive(){ const tested = allNodes.value.filter(n => delays.value[n] > 0); const pool = tested.length ? tested : allNodes.value; const top = pool.slice(0, 5)
  if (top.length && !top.some(isUSNode)) { const us = pool.find(isUSNode) || allNodes.value.find(isUSNode); if (us) { if (top.length >= 5) top[4] = us; else top.push(us) } }
  return top }
// 首页自动选择展示：最快 5 个（内部仍保底美国节点供 AI 工具，界面不写）；只展示不可点击，避免误点切换 IP 断连接
const homeFastestNodes = computed(() => fastestFive())
// 自动选择下拉：按延迟升序 10 个，200ms 以内的优先排满，不够再用更慢的补到 10 个；手动点选无感切换
const autoMenuOpen = ref(false)
// 下载流量：主进程每秒推 traffic（内核 downloadTotal 累计大小 + 差分速度，所有连接合计）；标题显示累计下载大小，曲线/当前/峰值是速度
const downHistory = ref(Array(60).fill(0))
const downTotal = ref(0)
const fmtBytes = v => { if (v == null || !Number.isFinite(v) || v <= 0) return '0'; const u = ['B','KB','MB','GB','TB']; let i = 0, n = Math.max(0, v); while (n >= 1024 && i < u.length - 1) { n /= 1024; i++ } return (i === 0 ? String(Math.round(n)) : n.toFixed(2)) + ' ' + u[i] }
const downTotalText = computed(() => fmtBytes(downTotal.value))
// 每日流量统计由主进程记账（每小时追加 traffic.log、凌晨汇总昨日），界面只显示今日/昨日/本小时
const trafficStats = ref(null)
const todayDownText = computed(() => fmtBytes(trafficStats.value?.todayDown))
const yesterdayDownText = computed(() => fmtBytes(trafficStats.value?.yesterdayDown))
const hourDownText = computed(() => fmtBytes(trafficStats.value?.hourDown))
const trafficLogPath = computed(() => trafficStats.value?.logFile || paths.value?.trafficLog || '~/Library/Application Support/VueClashMimoV1/logs/traffic.log')
// traffic.log 大小：打开时读一次，之后每小时整点更新一次（整点刚追加完上一小时流量）；不每秒刷新
const trafficLogSize = ref(null)
let trafficLogSizeHour = ''
const trafficLogSizeText = computed(() => trafficLogSize.value == null ? '0.00 MB' : (trafficLogSize.value / 1048576).toFixed(2) + ' MB')
const trafficLogTimeText = computed(() => { const d = new Date(nowTick.value); const prev = String(d.getHours()).padStart(2,'0') + ':00'; const next = String((d.getHours()+1)%24).padStart(2,'0') + ':00'; return '已记到 ' + prev + '，下次 ' + next + ' 追加' }) // traffic.log 每小时整点才追加上一小时，文件时间滞后是正常的，界面明说记到几点
function refreshTrafficLogSize(force) { const d = new Date(), hk = d.getFullYear() + '-' + (d.getMonth() + 1) + '-' + d.getDate() + ' ' + d.getHours(); if (!force && hk === trafficLogSizeHour) return; trafficLogSizeHour = hk
  apiInvoke('traffic-log-size').then(r => { trafficLogSize.value = Number(r?.size) || 0 }).catch(() => { if (Number.isFinite(trafficStats.value?.logSize)) trafficLogSize.value = trafficStats.value.logSize; else if (trafficLogSize.value == null) trafficLogSize.value = 0 }) }
async function openTrafficLog(){ let text=''
  try{ const r=await apiInvoke('read-traffic-log'); trafficLogSize.value=Number(r?.size)||0; text=String(r?.text||'') }
  catch(e){ text=''; console.warn('traffic.log 读取失败（可能还没生成）', e) }
  if(text.length>1000000) text='# 日志太长，只显示最后 1000000 个字符\n'+text.slice(-1000000)
  editorText.value=text; editor.value='traffic-log' }
const nowText = computed(() => { const d = new Date(nowTick.value); const p = x => String(x).padStart(2, '0'); return d.getFullYear() + '-' + p(d.getMonth() + 1) + '-' + p(d.getDate()) + ' ' + p(d.getHours()) + ':' + p(d.getMinutes()) + ':' + p(d.getSeconds()) })
const downNow = computed(() => downHistory.value[downHistory.value.length - 1] || 0)
const downMBs = computed(() => (downNow.value / 1048576).toFixed(2))
const downPeakMBs = computed(() => (Math.max(0, ...downHistory.value) / 1048576).toFixed(2))
const downHalfMBs = computed(() => (Math.max(0, ...downHistory.value) / 2097152).toFixed(2))
const downSpeedClass = computed(() => { const v = downNow.value / 1048576; return v >= 5 ? 'sp-fast' : v >= 1 ? 'sp-mid' : v > 0 ? 'sp-low' : 'sp-zero' })
const downLinePoints = computed(() => { const max = Math.max(1048576, ...downHistory.value); return downHistory.value.map((v,i) => (i/(downHistory.value.length-1)*600).toFixed(1) + ',' + (86 - v/max*80).toFixed(1)).join(' ') })
const downAreaPoints = computed(() => '0,90 ' + downLinePoints.value + ' 600,90')
const autoSelectNodes = computed(() => { const tested = allNodes.value.filter(n => delays.value[n] > 0); const pool = tested.length ? tested : allNodes.value; const fast = pool.filter(n => delays.value[n] && delays.value[n] <= 200); const fastSet = new Set(fast); const rest = pool.filter(n => !fastSet.has(n)); return [...fast, ...rest].slice(0, 10) })
async function pickAutoNode(n) { autoMenuOpen.value = false; if (n && n !== currentNode.value) await select('PROXY', n) }
const currentNode = computed(() => { let n = groups.value.find(x=>x.name==='PROXY')?.now || ''; for (let i=0;i<4;i++){ const g=groups.value.find(x=>x.name===n); if(!g?.now || g.now===n) break; n=g.now } return n })
const smartGroups = ['全球智能','香港智能','AI专用']
// 组链仅内部判定当前智能组，首页不显示
const currentGroupChain = computed(() => { const chain=[]; let n=groups.value.find(x=>x.name==='PROXY')?.now||''; for(let i=0;i<5&&n;i++){ chain.push(n); const g=groups.value.find(x=>x.name===n); if(!g?.now||g.now===n) break; n=g.now } return chain })
const currentNodeSelect = computed(() => smartGroups.find(sg=>currentGroupChain.value.includes(sg)) || currentNode.value)
const coreUptime = computed(() => { if (!coreRunning.value || !coreStartedAt.value) return '0:00:00'; const sec=Math.max(0,Math.floor((nowTick.value-coreStartedAt.value)/1000)); return Math.floor(sec/3600)+':'+String(Math.floor(sec%3600/60)).padStart(2,'0')+':'+String(sec%60).padStart(2,'0') })

// 国旗/地区只认节点名，不用出口 IP（出口 IP 归属地可能与节点名对不上，如新加坡节点出口查成洛杉矶）
const REGION_TABLE = [['新加坡|Singapore|\bSG\b','🇸🇬','新加坡'],['洛杉矶|Los Angeles|美国|United States|\bUS\b|硅谷|西雅图|纽约|达拉斯|芝加哥|圣何塞|凤凰城','🇺🇸','美国'],['日本|Japan|东京|大阪|\bJP\b','🇯🇵','日本'],['香港|Hong ?Kong|\bHK\b','🇭🇰','香港'],['台湾|Taiwan|台北|\bTW\b','🇹🇼','台湾'],['韩国|Korea|首尔|\bKR\b','🇰🇷','韩国'],['德国|Germany|法兰克福|\bDE\b','🇩🇪','德国'],['英国|United Kingdom|伦敦|\bGB\b|\bUK\b','🇬🇧','英国'],['法国|France|巴黎|\bFR\b','🇫🇷','法国'],['加拿大|Canada|多伦多|温哥华|\bCA\b','🇨🇦','加拿大'],['澳大利亚|Australia|悉尼|\bAU\b','🇦🇺','澳大利亚'],['印度|India|孟买|\bIN\b','🇮🇳','印度'],['荷兰|Netherlands|阿姆斯特丹|\bNL\b','🇳🇱','荷兰'],['马来西亚|Malaysia|吉隆坡|\bMY\b','🇲🇾','马来西亚'],['泰国|Thailand|曼谷|\bTH\b','🇹🇭','泰国'],['越南|Vietnam|\bVN\b','🇻🇳','越南'],['菲律宾|Philippines|马尼拉|\bPH\b','🇵🇭','菲律宾'],['印尼|Indonesia|雅加达|\bID\b','🇮🇩','印度尼西亚'],['土耳其|Turkey|\bTR\b','🇹🇷','土耳其'],['俄罗斯|Russia|莫斯科|\bRU\b','🇷🇺','俄罗斯']]
const EXTRA_REGIONS=[['澳门|Macau|Macao','🇲🇴','澳门'],['迪拜|阿联酋|Dubai|UAE','🇦🇪','阿联酋'],['以色列|Israel','🇮🇱','以色列'],['西班牙|Spain|马德里','🇪🇸','西班牙'],['意大利|Italy|米兰','🇮🇹','意大利'],['瑞士|Switzerland|苏黎世','🇨🇭','瑞士'],['瑞典|Sweden|斯德哥尔摩','🇸🇪','瑞典'],['波兰|Poland|华沙','🇵🇱','波兰'],['捷克|Czech|布拉格','🇨🇿','捷克'],['奥地利|Austria|维也纳','🇦🇹','奥地利'],['比利时|Belgium','🇧🇪','比利时'],['爱尔兰|Ireland|都柏林','🇮🇪','爱尔兰'],['芬兰|Finland','🇫🇮','芬兰'],['挪威|Norway','🇳🇴','挪威'],['丹麦|Denmark','🇩🇰','丹麦'],['葡萄牙|Portugal','🇵🇹','葡萄牙'],['希腊|Greece','🇬🇷','希腊'],['匈牙利|Hungary','🇭🇺','匈牙利'],['罗马尼亚|Romania','🇷🇴','罗马尼亚'],['乌克兰|Ukraine','🇺🇦','乌克兰'],['哈萨克斯坦|Kazakhstan','🇰🇿','哈萨克斯坦'],['柬埔寨|Cambodia','🇰🇭','柬埔寨'],['缅甸|Myanmar','🇲🇲','缅甸'],['尼泊尔|Nepal','🇳🇵','尼泊尔'],['巴基斯坦|Pakistan','🇵🇰','巴基斯坦'],['新西兰|New Zealand|奥克兰','🇳🇿','新西兰'],['巴西|Brazil|圣保罗','🇧🇷','巴西'],['墨西哥|Mexico','🇲🇽','墨西哥'],['阿根廷|Argentina','🇦🇷','阿根廷'],['智利|Chile','🇨🇱','智利'],['南非|South Africa','🇿🇦','南非'],['埃及|Egypt','🇪🇬','埃及'],['尼日利亚|Nigeria','🇳🇬','尼日利亚'],['肯尼亚|Kenya','🇰🇪','肯尼亚'],['冰岛|Iceland','🇮🇸','冰岛'],['卢森堡|Luxembourg','🇱🇺','卢森堡']]
const ALL_REGIONS=[...REGION_TABLE,...EXTRA_REGIONS]
// 节点名自带国旗就用自带的（订阅原名），没带按名字认国家补国旗，美国也补；认不出用🌐
const flagOf=n=>{const t=displayNode(n);const m=t.match(/^[\u{1F1E6}-\u{1F1FF}]{2}/u);if(m)return m[0];const hit=ALL_REGIONS.find(r=>new RegExp(r[0],'i').test(t));return hit?hit[1]:'🌐'}
const cleanNodeName=n=>displayNode(n).replace(/^[\u{1F1E6}-\u{1F1FF}]{2}\s*/u,'').replace(/^🌐\s*/,'').replace(/[\uFFFD\uFFFC]/g,'').trim()
const labelCache=new Map()
const nodeLabel=n=>{ let v=labelCache.get(n); if(v===undefined){ if(labelCache.size>2000) labelCache.clear(); v=flagOf(n)+' '+cleanNodeName(n); labelCache.set(n,v) } return v } // 国旗要扫 40+ 地区正则，节点列表每行每帧都算太浪费
const nodeRegionInfo = computed(() => { const n = displayNode(currentNode.value); const hit = ALL_REGIONS.find(r => new RegExp(r[0], 'i').test(n)); return { flag: flagOf(currentNode.value), region: hit ? hit[2] : '' } })
const flagText = computed(() => nodeRegionInfo.value.flag)
const nodeRegion = computed(() => nodeRegionInfo.value.region)
async function copyPort(){ await copyText('127.0.0.1:'+port.value) }

// ---- 首页：节点详情/协议/局域网 ----
const allowLan = ref(false), nodeDetail = ref(null)
// 八协议均由打包的 mihomo v1.19.35 内核真支持（2026-12-20 逐个用内核 -t 验过配置可加载）；
// type 是订阅 YAML 里要写的真值：Shadowsocks 必须写 ss（写 shadowsocks 内核报错），模板字段按各协议真字段写。
const protocols = [
  { label: 'VLESS', type: 'vless', template: 'name: 节点名\ntype: vless\nserver: 服务器地址\nport: 443\nuuid: 你的UUID\nnetwork: tcp\ntls: true\nservername: 域名\nudp: true' },
  { label: 'VMess', type: 'vmess', template: 'name: 节点名\ntype: vmess\nserver: 服务器地址\nport: 443\nuuid: 你的UUID\nalterId: 0\ncipher: auto\ntls: true\nservername: 域名\nnetwork: tcp\nudp: true' },
  { label: 'Trojan', type: 'trojan', template: 'name: 节点名\ntype: trojan\nserver: 服务器地址\nport: 443\npassword: 你的密码\nsni: 域名\nudp: true' },
  { label: 'Shadowsocks', type: 'ss', template: 'name: 节点名\ntype: ss\nserver: 服务器地址\nport: 8388\ncipher: aes-128-gcm\npassword: 你的密码\nudp: true' },
  { label: 'Hysteria2', type: 'hysteria2', template: 'name: 节点名\ntype: hysteria2\nserver: 服务器地址\nport: 443\npassword: 你的密码\nsni: 域名' },
  { label: 'TUIC', type: 'tuic', template: 'name: 节点名\ntype: tuic\nserver: 服务器地址\nport: 443\nuuid: 你的UUID\npassword: 你的密码\nsni: 域名\ncongestion-controller: bbr\nalpn: [h3]' },
  { label: 'WireGuard', type: 'wireguard', template: 'name: 节点名\ntype: wireguard\nserver: 服务器地址\nport: 51820\nprivate-key: 你的私钥\npublic-key: 服务器公钥\nip: 172.16.0.2\nudp: true' },
  { label: 'AnyTLS', type: 'anytls', template: 'name: 节点名\ntype: anytls\nserver: 服务器地址\nport: 443\npassword: 你的密码\nsni: 域名\nudp: true' },
  { label: 'HTTP', type: 'http', template: 'name: 节点名\ntype: http\nserver: 服务器地址\nport: 8080\nusername: 用户名（没有可删）\npassword: 密码（没有可删）\ntls: false' },
  { label: 'SOCKS5', type: 'socks5', template: 'name: 节点名\ntype: socks5\nserver: 服务器地址\nport: 1080\nusername: 用户名（没有可删）\npassword: 密码（没有可删）\nudp: true' },
]
// 订阅实际协议构成：聚合所有订阅的 types（主进程按订阅原文统计），不是界面写死的
const subProtocolCounts = computed(() => { const c={}; for(const s of subs.value) for(const [k,v] of Object.entries(s.types||{})) c[k==='shadowsocks'?'ss':k]=(c[k==='shadowsocks'?'ss':k]||0)+v; return c })
const subProtocolKinds = computed(() => protocols.filter(p=>subProtocolCounts.value[p.type]).length)
const currentProtocol = computed(() => { const t = String(nodeDetail.value?.type || nodeTypes.value[currentNode.value] || '').toLowerCase(); return t === 'shadowsocks' ? 'ss' : t })
const localIp = computed(() => (eth.value?.active && eth.value?.ip) || wifi.value?.ip || eth.value?.ip || '')
const lastDelayAt = ref('')
// P1-001：前端等待时限必须 ≥ 后端最坏耗时，否则界面先超时而后端仍在提交（结果未知）。state 8s；测速/订阅下载/测速全部节点单独放宽
const IPC_TIMEOUT_MS = { state: 8000, speedtest: 60000, delay: 90000, 'import-sub': 60000, 'refresh-sub': 90000, 'proxy-info': 30000, 'geo-update': 60000 }
const apiInvoke = (ch, arg) => { if (!window.api?.invoke) return Promise.reject(new Error('接口未加载（Tauri 桥接没挂上），订阅还在本机没丢；请 Cmd+Q 完全退出 ClashMimoV1 再重新打开')); return invokeWithTimeout(window.api.invoke, ch, arg, IPC_TIMEOUT_MS[ch] || 20000) }
async function copyText(t){ if(!t) return false; try{ await apiInvoke('copy-text', String(t)); msg.value='已复制'; return true }catch{ try{ await navigator.clipboard.writeText(String(t)); return true }catch{ err.value='复制失败'; return false } } }
async function copyProtocol(pr){ if (!pr) return; if (await copyText(pr.template)) { copiedProto.value=pr.label; setTimeout(()=>{ if(copiedProto.value===pr.label) copiedProto.value='' }, 2500) } }
async function toggleLan(){ allowLan.value=!allowLan.value; try { await call('settings',{allowLan:allowLan.value}); msg.value=allowLan.value?'已允许局域网连接':'已关闭局域网连接' } catch { allowLan.value=!allowLan.value } }
async function pickDns(e){ if(e.target.value==='custom'){ page.value='settings'; refresh() } else { dnsOverride.value=''; await saveDns() } }
async function loadNodeDetail(){ const name = currentNode.value; if (!name) { nodeDetail.value = null; return } try{ const d = await apiInvoke('node-detail', name); if (currentNode.value === name) nodeDetail.value = d }catch{ /* 查失败保留上次详情，不闪空 */ } }
const pageTitle = computed(() => ({home:'首页',proxy:'节点',sub:'订阅',rules:'规则',connections:'连接',logs:'日志',settings:'设置'})[page.value])
// 延迟浅色配色：≤200 绿三档(≤66浅绿/≤133青绿/≤200葱绿)、201–300 浅蓝三档(≤233/≤266/≤300)、>300 浅黄；>500 折叠不展示（见 isFolded）
const delayClass = d => !d?'timeout':d<=66?'g1':d<=133?'g2':d<=200?'g3':d<=233?'b1':d<=266?'b2':d<=300?'b3':'slow'
// 节点名清洗：订阅下载旧版按分片解码，emoji/汉字被切开会留下 �(U+FFFD) 黑菱形问号，显示前全清掉再补国旗
const displayNode = n => String(n || '').replace(/^\[[^\]]+\]\s*/, '').replace(/[\uFFFD\uFFFC\u0000-\u001F\u007F]/g, '').replace(/\s{2,}/g, ' ').trim() // 只显示节点名，不显示 [订阅名] 前缀
const dragIdx=ref(-1); async function dropSub(idx){if(dragIdx.value<0||dragIdx.value===idx)return;const a=[...subs.value];const [x]=a.splice(dragIdx.value,1);a.splice(idx,0,x);subs.value=a;dragIdx.value=-1;await call('reorder-subs',a.map(x=>x.id))}
const paths = ref(null)
const fmtTypes = t => Object.entries(t || {}).sort((a,b)=>b[1]-a[1]).map(([k,v]) => (k==='ss'?'Shadowsocks':k) + ' ' + v).join(' · ')
async function loadSubUrls(){ const m={...subUrls.value}; await Promise.all(subs.value.map(async x=>{ try{ m[x.id]=await apiInvoke('get-sub-url',x.id)||'' }catch{ m[x.id]='' } })); subUrls.value=m }
// get-* 是读数据（config/订阅原文/链接），返回值绝不能当提示文字打到页面上
async function call(ch, arg) { try { const r = await apiInvoke(ch, arg); if (err.value) err.value=''; if (typeof r === 'string' && !ch.startsWith('get-') && ch !== 'toggle' && ch !== 'tun') msg.value = r; return r } catch(e) { const m = e.message.replace(/^Error invoking remote method '[^']+': (Error: )?/, ''); if (err.value !== m) err.value = m; throw e } } // 系统代理/TUN 开关不弹任何提示，开关状态本身就是反馈；真出错仍走 err 红字
const IP_CACHE_FRESH_MS = 5 * 60 * 1000
const ipErrText = e => String(e?.message||e).replace(/^Error invoking remote method '[^']+': (Error: )?/, '')
async function loadIpInfo(manual) {
  if (!coreRunning.value && !running.value && !tun.value) { if (manual) { ipError.value='内核未运行，查不了代理 IP'; if (ipInfo.value?.ip) ipInfoStale.value=true; err.value=ipError.value } return }
  if (!subs.value.length) { ipInfo.value=null; ipInfoStale.value=false; ipError.value='没有订阅，先导入订阅'; return }
  // 只在切换节点时更新：同节点且结果新鲜（无错误/未标旧）就不重复查（挂载时 doRefresh 与 onMounted、切换时 refresh 与 seamlessSwitch 会各调一次，原来每次都真查两遍）；手动点刷新才强制重查；失败（15 秒后）允许自动重试，不能因为旧结果还在就永远不再查
  if (!manual && (ipLoading.value || (ipInfo.value?.ip && !ipError.value && !ipInfoStale.value && lastIpQueriedNode === currentNode.value))) return
  const node = currentNode.value; lastIpQueriedNode = node; const seq=++ipSeq; ipLoading.value=true
  // 已切到新节点但旧 IP 还挂着：先标「旧结果，可能已失效」，不冒充当新节点出口，查成功再清
  if (ipInfo.value?.ip && ipInfoNode && ipInfoNode !== node) { ipInfoStale.value = true; ipError.value='节点已切换，正在确认新出口 IP…' }
  try { const r=await apiInvoke('proxy-info'); if(seq!==ipSeq) return; if(r && r.ok===false) throw new Error(r.err||'查询失败'); ipInfo.value=r; ipInfoNode=node; ipInfoStale.value=false; ipError.value=''; ipRetryAt=0; const ts=Date.now(); ipInfoAt.value=new Date(ts).toLocaleTimeString(); ipCache = { node, info: r, ts }; try { localStorage.setItem('vueclashmimo-gptv1-ip-cache', JSON.stringify(ipCache)) } catch {} }
  catch(e){ if(seq===ipSeq) { const why=ipErrText(e); if (ipInfo.value?.ip) { ipInfoStale.value=true; ipError.value='查询失败：'+why+'（上方为上次成功结果，可能已失效；15 秒后自动重试，也可点刷新）' } else { ipInfoStale.value=false; ipError.value='查询失败：'+why+'（当前节点可能连不通，15 秒后自动重试，也可点刷新）' } ipRetryAt=Date.now()+15000 } /* 失败原因显示在 IP 卡里，不弹框；保留上次结果但标旧，15 秒后自动重试，不再一直空白 */ }
  finally{ if(seq===ipSeq) ipLoading.value=false } }
async function loadRules() { try { rulesInfo.value = await apiInvoke('rules-info') } catch (e) { console.warn('规则读取失败', e); if (page.value === 'rules') err.value = '规则读取失败：' + String(e.message || e).replace(/^Error invoking remote method '[^']+': (Error: )?/, '') } }
async function addRule() { try { await call('add-rule', newRule.value); newRule.value=''; await loadRules() } catch {} }
async function delRule(r) { try { await call('delete-rule', r); await loadRules() } catch {} }
async function restoreRules() { try { await call('restore-rules'); await loadRules() } catch {} }
async function clearLogs(){ try { await call('clear-logs'); logList.value=[]; logCounts.value={}; logClearedAt.value=0 } catch {} }
async function loadLogs() { try { const r = await apiInvoke('logs'); logList.value = r.logs; logCounts.value = r.counts; logLevel.value = r.logLevel } catch (e) { console.warn('日志读取失败', e); if (page.value === 'logs') err.value = '日志读取失败：' + String(e.message || e).replace(/^Error invoking remote method '[^']+': (Error: )?/, '') } }
const connections = ref([]), connSearch = ref(''), connDownTotal = ref(0), connUpTotal = ref(0)
async function loadConnections() { try { const r = await apiInvoke('connections'); connections.value = r.connections || []; connDownTotal.value = r.downloadTotal || 0; connUpTotal.value = r.uploadTotal || 0 } catch (e) { console.warn('连接读取失败', e) } }
async function closeConnection(id) { try { await call('close-connection', id); await loadConnections() } catch {} }
async function saveLogLevel() { if(stateHealth.value!=='ready'){ toggleError.value='应用状态尚未确认，暂不能保存依赖当前配置的设置'; return } try { await call('settings', { logLevel: logLevel.value }) } catch { await refresh().catch(()=>{}) } }
let networkInFlight = false
async function loadNetwork(force) { if (networkInFlight && !force) return; networkInFlight = true; try { const n = await apiInvoke('network-info', !!force); wifi.value = n.wifi; ethernet.value = n.ethernet || [] } catch(e) { wifi.value = { ok:false, err:e.message } } finally { networkInFlight = false } }
// refresh 合并：3 秒定时器与手动操作撞车时不并发跑两遍；进行中再调只排队补跑一次，保证操作后状态不丢
let refreshPromise = null, refreshQueued = false
let proxyDesired = null, tunDesired = null // 开关处理中以用户最后一次点击为准，3秒刷新不许覆盖乐观状态
function refresh() { if (refreshPromise) { refreshQueued = true; return refreshPromise } refreshPromise = (async () => { do { refreshQueued = false; await doRefresh() } while (refreshQueued) })().finally(() => { refreshPromise = null }); return refreshPromise }
let lastSubsSig = '', lastProxiesSig = '', lastRulesAt = 0, lastDetailNode = '', versionQueryInFlight = false
// 开代理自动测速：系统代理/TUN 从关到开（含打开软件时已开着）就自动测全部节点，测完才隐藏 Timeout/慢；
// 关代理立刻全部显示。开关切换时清空本轮已测集合，历史记录不许直接隐藏。
let lastProxyOn = null, autoTestPending = false
function flushAutoTest() {
  if (stateHealth.value !== 'ready') return
  if (!autoTestPending || proxyBusy.value || tunBusy.value || testing.value.size) return
  if (!(running.value || tun.value) || !proxyGroups.value.length) { autoTestPending = false; return }
  autoTestPending = false
  testDelay('全部')
}
async function readStateSnapshot() {
  return validateStateSnapshot(await apiInvoke('state'))
}
async function doRefresh() {
  let s = null
  try {
    if (stateHealth.value !== 'ready') stateHealth.value = 'loading'
    s = await readStateSnapshot()
    stateHealth.value = 'ready'; stateHealthMessage.value = ''
  } catch (e) {
    stateHealth.value = 'error'
    stateHealthMessage.value = String(e?.message || e).slice(0, 300)
    console.warn('应用状态读取失败：状态保持未知，继续刷新独立业务数据', e)
  }
  if (s) { if (proxyDesired === null) running.value = typeof s.runState?.effectiveProxy === 'boolean' ? s.runState.effectiveProxy : s.running; proxyOther.value = s.systemProxyOwner === 'other' ? (s.systemProxyOther || '') : ''; activeService.value = s.activeServiceNow || ''; proxyOwner.value = s.systemProxyOwner || 'unknown'; proxyState.value = s.runState?.proxyState || (s.running ? 'active' : 'off'); proxyError.value = s.runState?.proxyError || ''; externalReleased.value = !!s.runState?.externalReleased; manualRequired.value = !!s.runState?.manualRequired; coreRunning.value = !!s.coreRunning; coreStartedAt.value = s.coreStartedAt || 0; nowTick.value = Date.now(); mode.value = s.mode; sub.value = s.subscription; const subsSig = JSON.stringify(s.subscriptions || []); if (subsSig !== lastSubsSig) { lastSubsSig = subsSig; subs.value = s.subscriptions || []; loadSubUrls() } currentSubId.value = s.currentSubId; port.value = s.port; autostart.value = s.autostart; if (tunDesired === null) tun.value = typeof s.runState?.tun === 'boolean' ? s.runState.tun : !!s.tun; forcedApps.value = s.forcedProxyApps || []; dnsOverride.value=s.dnsOverride||''; ipv6.value=!!s.ipv6; allowLan.value=!!s.allowLan; subAutoUpdateHours.value = s.subAutoUpdateHours ?? 24; if(s.tunSettings && !tunSettingsDirty) tunSettings.value={stack:'mixed',dnsMode:'hijack',device:'utun',autoRoute:true,strictRoute:false,autoDetectInterface:true,dnsHijack:'any:53',mtu:1500,...s.tunSettings}; paths.value=s.paths||null; if (s.traffic) trafficStats.value = s.traffic
  const proxyOn = !!(running.value || tun.value)
  if (lastProxyOn !== proxyOn) { const first = lastProxyOn === null; lastProxyOn = proxyOn; testedNodes.value = new Set(); if (proxyOn) autoTestPending = true; else autoTestPending = false; if (first && !proxyOn) autoTestPending = false }
  logLevel.value = s.logLevel || 'warning' // 内核版本定下来后不再每 3 秒问一遍
  // 版本/规则/日志读取是独立 IPC：即使 state 通道故障也继续执行，不与主状态绑定。
  if ((!version.value || version.value.includes('启动中')) && !versionQueryInFlight) {
    versionQueryInFlight = true
    apiInvoke('version').then(r => { version.value = r?.version || '' }).catch(e => console.warn('内核版本读取失败，保留应用界面：', e)).finally(() => { versionQueryInFlight = false })
  }
  if ((page.value==='rules' || page.value==='home') && Date.now() - lastRulesAt > 15000) { lastRulesAt = Date.now(); loadRules() }
  if (page.value==='logs' && !logPaused.value) loadLogs()
  if (page.value==='connections') loadConnections()
  // 内核启动自动运行；没起来时主进程按订阅原文返回分组/节点，打开即显示，不等系统代理
  // 节点数据是可选业务能力：失败只保留上次节点快照，不得中断首页/设置/其他页面刷新。
  let p = { proxies: {} }
  try { p = await apiInvoke('proxies') || { proxies: {} } }
  catch (e) { console.warn('节点数据刷新失败，保留上次节点快照：', e) }
  // 回包没有 proxies（后端解析失败等）且订阅明明有节点时，绝不清空已有分组让节点页变空；
  // 保留上一份分组，等下次刷新拿到真数据（后端同时已记 error.log 并回静态兜底）。
  if (!p.proxies || !Object.keys(p.proxies).length) {
    if (subs.value.length && groups.value.length) { flushAutoTest(); return }
  }
  // 分组/订阅没变就不换新数组，避免每 3 秒全量重渲染（最快五/下拉排序等 computed 跟着重算）
  const proxiesSig = JSON.stringify(Object.values(p.proxies || {}).map(x => [x.name, x.now || '', (x.all || []).join(',')]))
  if (proxiesSig !== lastProxiesSig) { lastProxiesSig = proxiesSig; groups.value = Object.values(p.proxies || {}).filter(x => x.all && x.all.length); nodeTypes.value = Object.fromEntries(Object.values(p.proxies||{}).map(x=>[x.name,x.type||''])) }
  let delaysChanged = false; const nextDelays = { ...delays.value }
  for (const x of Object.values(p.proxies||{})) { const h=x.history||[]; const d = h.length ? h[h.length-1].delay : 0; if (h.length && nextDelays[x.name] !== d) { nextDelays[x.name] = d; delaysChanged = true } } // history 只作延迟显示参考；隐藏必须代理/TUN 开+本轮测过，历史 Timeout 不直接隐藏
  if (delaysChanged) delays.value = nextDelays
  if (currentNode.value && currentNode.value !== lastNodeForIp) { lastNodeForIp = currentNode.value
    if (!ipInfo.value && ipCache?.node === currentNode.value && ipCache.info?.ip) { ipInfo.value = ipCache.info; ipInfoNode = currentNode.value; lastIpQueriedNode = currentNode.value; const ts = Number(ipCache.ts || 0); ipInfoAt.value = ts ? new Date(ts).toLocaleTimeString() : ''; if (!ts || Date.now() - ts > IP_CACHE_FRESH_MS) { ipInfoStale.value = true; loadIpInfo() } } // 热更新重挂载同节点且缓存新鲜才直接显示不查；跨启动/超过 5 分钟的旧缓存先标「旧结果」再后台重查，不冒充当次结果
    else loadIpInfo() } // 节点真变了才查，保留旧 IP 显示直到新结果回来，不闪空白/断开；无定时查询
  const hist = p.proxies?.[currentNode.value]?.history || []
  delayMs.value = delays.value[currentNode.value] || hist[hist.length - 1]?.delay || 0
  if (currentNode.value !== lastDetailNode) { lastDetailNode = currentNode.value; loadNodeDetail() } // 节点没变不每 3 秒查详情（主进程要翻订阅原文）
  }
  // state 不可用时，节点数据仍可独立刷新；但禁止依赖未知运行状态自动切换或启动测速。
  if (stateHealth.value === 'ready' && (!ipInfo.value?.ip || ipInfoStale.value) && coreRunning.value && subs.value.length && !ipLoading.value && Date.now() >= ipRetryAt) loadIpInfo()
  if (stateHealth.value === 'ready') maybeAutoSwitch() // 延迟数据更新后才判定：美国 ≤300 不动、>300/连不通才换、香港兜底
  flushAutoTest() // 刚开代理/TUN：自动测全部节点（busy 时等开关操作结束再测，见 toggle/toggleTun）
}
async function toggle() { if (stateHealth.value !== 'ready') { toggleError.value='应用状态尚未确认，请先重新读取状态；为避免误操作，当前开关暂不可用'; return } const target = !(proxyDesired ?? running.value); if (target && !subs.value.length) { msg.value=''; err.value='没有订阅，不能打开系统代理：先到「订阅」页导入订阅链接（错误已记入日志）'; page.value='sub'; return } proxyDesired = target; running.value = target; proxyState.value = target ? 'active' : 'off'; msg.value=''; toggleError.value=''; if (proxyBusy.value) return; proxyBusy.value = true; try { while (proxyDesired !== null) { const want = proxyDesired; try { await call('toggle', want); if (proxyDesired === want) proxyDesired = null } catch(e) { if (proxyDesired === want) { proxyDesired = null; running.value = !want; proxyState.value = want ? 'off' : 'active'; toggleError.value=(want?'打开':'关闭')+'失败：'+String(e?.message||e)+(want?'（系统代理未指向本软件、网络不受影响；详情记入 error.log）':'（详情记入 error.log）') } } } refresh().catch(()=>{}) } finally { proxyBusy.value = false; flushAutoTest() } } // 独立开关：立即动画、最后一次点击排队生效，不等 TUN、不被刷新覆盖
// TUN 直接开关不弹确认框（2026-12-22 用户要求）；首次装特权助手仍需系统管理员密码框，那是系统框不是应用弹框
async function toggleTun() { if (stateHealth.value !== 'ready') { toggleError.value='应用状态尚未确认，请先重新读取状态；为避免误操作，当前开关暂不可用'; return } const target = !(tunDesired ?? tun.value); tunDesired = target; tun.value = target; msg.value=''; toggleError.value=''; if (tunBusy.value) return; tunBusy.value = true; try { while (tunDesired !== null) { const want = tunDesired; try { await call('tun', want); if (tunDesired === want) tunDesired = null } catch(e) { if (tunDesired === want) { tunDesired = null; tun.value = !want; toggleError.value='TUN 操作失败：'+String(e?.message||e)+'（详情记入 error.log）' } } } refresh().catch(()=>{}) } finally { tunBusy.value = false; flushAutoTest() } } // 独立开关：立即动画、最后一次点击排队生效，不等系统代理
// 无感切换：先预热新节点（delay 拨号建连+DNS），再只改选择器指向；不关现有连接、不重启内核、不动系统代理。
// 切换中不设 busy、不清旧 IP，状态显示「切换中…」而非断开；旧连接走旧节点自然结束，新请求走新节点。
async function seamlessSwitch(target, doSwitch) {
  if (switching.value) return
  switching.value = true; msg.value = ''
  try {
    if (target && !smartGroups.includes(target) && !groups.value.some(x => x.name === target)) {
      const warm = apiInvoke('delay', target).then(d => { if (d && d[target]) delays.value = mergeDelayResults(delays.value, d) }).catch(() => {})
      await Promise.race([warm, new Promise(r => setTimeout(r, 1800))]) // 预热最多等1.8s，超时照常切不卡住
    }
    await doSwitch()
    await refresh(); loadIpInfo()
  } catch {} finally { switching.value = false }
}
// 粘性自动选择（只管「全球智能」）：当前美国节点 ≤300ms 不动（≤200 更不用切），不因别的节点快几十 ms 就换 IP；
 // 美国 >300ms 或连不通才换：优先 ≤300ms 的最快美国，美国全不可用才换香港；已在香港时美国 ≤200ms 才切回（200/300 迟滞防来回跳）。
 // 全球智能在主进程是 select 组（旧主进程还是 url-test 时 type 不是 Selector，直接跳过不乱切）；手动选的节点不在此列，永不自动动。
let lastAutoSwitchAt = 0
function autoSwitchTarget(cur, pool, dl) {
  const best = pred => pool.filter(n => n !== cur && pred(n) && dl[n] > 0).sort((a, b) => dl[a] - dl[b])[0] || ''
  const bestUS = best(isUSNode), bestHK = best(isHKNode)
  const d = dl[cur] || 0, tested = cur in dl
  if (isUSNode(cur)) {
    if (!tested || (d > 0 && d <= 300)) return ''
    return (bestUS && dl[bestUS] <= 300) ? bestUS : (bestHK && (!d || dl[bestHK] < d) ? bestHK : '')
  }
  if (isHKNode(cur)) {
    if (bestUS && dl[bestUS] <= 200) return bestUS
    if (tested && (!d || d > 300) && bestUS && dl[bestUS] <= 300) return bestUS
  }
  return ''
}
function maybeAutoSwitch() {
  if (!coreRunning.value || switching.value || busy.value || testing.value.size) return
  if (!currentGroupChain.value.includes('全球智能') || nodeTypes.value['全球智能'] !== 'Selector') return
  if (Date.now() - lastAutoSwitchAt < 60000) return
  const cur = currentNode.value; if (!cur || smartGroups.includes(cur)) return
  const pool = groups.value.find(x => x.name === '全球智能')?.all || []
  const target = autoSwitchTarget(cur, pool, delays.value)
  if (!target) return
  lastAutoSwitchAt = Date.now()
  seamlessSwitch(target, async () => { await apiInvoke('select-proxy', { group: '全球智能', name: target }) })
}
async function setMode(m) { if(stateHealth.value!=='ready'){ toggleError.value='应用状态尚未确认，暂不能修改代理模式'; return } const prev = mode.value; mode.value = m; try { await call('mode', m) } catch { mode.value = prev } }
async function importSub() { if (!subUrl.value) return; busy.value = true; try { const r = await call('import-sub', {url: subUrl.value, name: subName.value}); msg.value = r.msg; subUrl.value=''; subName.value=''; await refresh() } catch {} busy.value = false }
async function pasteSub() { try { subUrl.value = String(await apiInvoke('read-clipboard')||'').trim() } catch (e) { err.value = '粘贴失败：剪贴板读不到，用 Cmd+V 手动粘贴订阅链接' } }
async function refreshAllSubs() { busy.value = true; let fail = 0; for (const s of subs.value) { try { await call('refresh-sub', s.id) } catch { fail++ } } await refresh().catch(()=>{}); if (fail) err.value = `全部更新：${subs.value.length - fail} 个成功，${fail} 个失败（原因看日志）`; busy.value = false }
async function subAction(ch, id) { if (ch === 'switch-sub') msg.value = ''; busy.value = true; try { await call(ch, id); await refresh() } catch {} busy.value = false }
const isActiveNode = (g, n) => g.now === n || currentNode.value === n
async function select(g, n) {
  await seamlessSwitch(n, async () => { if (groups.value.some(x => x.name === n)) await call('select-proxy', {group:g, name:n}); else await call('select-node', n) })
}
async function testDelay(g) {
  if (testing.value.size) return
  // 先把要测的节点全部切到 test…（含平时隐藏的 Timeout/慢节点，手动测试时才临时显示一起测，通了回来、仍连不通继续隐藏）
  const names = g === '全部' ? [...new Set(proxyGroups.value.flatMap(x => x.all || []))] : [...(groups.value.find(x => x.name === g)?.all || [])]
  testing.value = new Set(names); msg.value = ''
  const t0 = Date.now()
  try {
    const d = await call('delay', g)
    const wait = 1000 - (Date.now() - t0); if (wait > 0) await new Promise(r => setTimeout(r, wait)) // test 至少显示 1 秒再更新
    // 内核未起/端口冲突时后端直接报错或不返回该节点：不写 delays、不记 Timeout、不隐藏，真实错误已进 error.log
    delays.value = mergeDelayResults(delays.value, d); recordDelayResults(d)
    if (typeof d?.[currentNode.value] === 'number') { delayMs.value = d[currentNode.value]; lastDelayAt.value = new Date().toLocaleTimeString() }
  } catch(e) { err.value='测速没测成：'+String(e?.message||e)+'。这次不记 Timeout，节点不会被隐藏（详情记入 error.log）' } finally { testing.value = new Set() }
}
async function testCurrentNode() { if (!currentNode.value || busy.value || testing.value.size) return; busy.value = true; testing.value = new Set([currentNode.value]); const t0 = Date.now(); try { const d = await call('delay', currentNode.value); const wait = 1000 - (Date.now() - t0); if (wait > 0) await new Promise(r => setTimeout(r, wait)); delays.value = mergeDelayResults(delays.value, d); recordDelayResults(d); if (typeof d?.[currentNode.value] === 'number') { delayMs.value = d[currentNode.value]; lastDelayAt.value = new Date().toLocaleTimeString() } } catch {} testing.value = new Set(); busy.value = false }
async function saveSettings() { if(stateHealth.value!=='ready'){ toggleError.value='应用状态尚未确认，暂不能保存依赖当前配置的设置'; return } try { await call('settings', {port: port.value, autostart: autostart.value}) } catch { await refresh().catch(()=>{}) } } // 校验失败等业务错误：只记 error.log，不再变成未捕获拒绝弹「界面出错」全局框（点测 2026-12-23 复现）
// 定时器/监听句柄全保存，卸载时清理：热更新重挂载不叠加（traffic 监听 preload 没暴露 off，用 disposed 守卫挡住旧回调）
let disposed = false, networkTimer = null, refreshTimer = null, clockTimer = null, refreshFailStreak = 0, refreshRetryAt = 0
const onDocClick = e => { if (!e.target.closest?.('.p-auto-wrap')) autoMenuOpen.value = false }
// 点 X 关闭动画（热更新版）：旧主进程没拦截 close、窗口直接销毁像闪退，界面层用 beforeunload 先拦住，
// 240ms 缩小+下沉+淡出收下去再真关。热更新重载不能误拦：轮询 index.html 内容，变了说明主进程马上要
// loadFile 热刷新，放行；Cmd+Q 退出也放行不拦。打包新版主进程后 close 被主进程拦截 hide，本逻辑不触发。
let closeTimer = null
const onCloseRequested = () => { if (closingWindow.value) return; closingWindow.value = true; closeTimer = setTimeout(() => { apiInvoke('hide-window').catch(()=>{}); setTimeout(() => { closingWindow.value = false }, 60) }, 240) }
onMounted(() => { window.api?.on?.('traffic', t => { if (disposed) return; const hist = downHistory.value; hist.push(Math.max(0, t?.down || 0)); hist.shift(); if (Number.isFinite(t?.downTotal)) downTotal.value = Math.max(0, t.downTotal); if (Number.isFinite(t?.todayDown)) trafficStats.value = t }); clockTimer = setInterval(() => { nowTick.value = Date.now(); refreshTrafficLogSize(false) }, 1000); document.addEventListener('click', onDocClick); window.api?.on?.('close-requested', onCloseRequested); window.api?.on?.('log-batch', entries => { if (disposed || !Array.isArray(entries) || logPaused.value) return; const seen = new Set(logList.value.map(l => l.seq).filter(Boolean)); const fresh = entries.filter(e => e && !seen.has(e.seq)).map(e => ({ level: e.level, line: e.line, seq: e.seq })); if (fresh.length) { logList.value = [...logList.value, ...fresh].slice(-3000); const c = { ...logCounts.value }; for (const e of fresh) c[e.level] = (c[e.level] || 0) + 1; logCounts.value = c } }); window.api?.on?.('callback-alert', t => { if (!disposed) toggleError.value=String(t || '桌面 App 登录回调可能失败') }); refresh().then(() => { refreshTrafficLogSize(true); loadIpInfo() }).catch(() => {}); networkTimer = setInterval(() => { if (!document.hidden) loadNetwork(false) }, 5000); refreshTimer = setInterval(() => { nowTick.value = Date.now(); if (!document.hidden && Date.now() >= refreshRetryAt) refresh().then(() => { refreshFailStreak = 0 }).catch(() => { refreshFailStreak++; refreshRetryAt = Date.now() + Math.min(15000, 3000 * 2 ** refreshFailStreak) }) }, 3000) })
onUnmounted(() => { disposed = true; clearInterval(networkTimer); clearInterval(refreshTimer); clearInterval(clockTimer); clearTimeout(closeTimer); document.removeEventListener('click', onDocClick) })
</script>
<style src="./styles/app.css"></style>
