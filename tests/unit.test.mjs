
import test from 'node:test'; import assert from 'node:assert'; import fs from 'node:fs';
// 2026-12-27 app.rs 业务拆为 app_parts/*.rs（include! 同模块展开）；读 app.rs 时按 include 顺序展开回原文，契约断言不变
const read=p=>{let s=fs.readFileSync(new URL(p,import.meta.url),'utf8');if(p.endsWith('src-tauri/src/app.rs'))s=s.replace(/^include!\("([^"]+)"\);$/gm,(_,rel)=>fs.readFileSync(new URL('../src-tauri/src/'+rel,import.meta.url),'utf8').replace(/\n$/,''));return s};
// 六页拆组件后界面源码 = App.vue + components/*.vue 合并读，断言不因拆分失效
const vueAll=()=>read('../src/App.vue')+fs.readdirSync(new URL('../src/components/',import.meta.url)).filter(f=>f.endsWith('.vue')).map(f=>read('../src/components/'+f)).join('\n')+(fs.existsSync(new URL('../src/styles/app.css',import.meta.url))?read('../src/styles/app.css'):'');
test('version consistent package/tauri/cargo',()=>{const v=JSON.parse(read('../package.json')).version;assert.equal(JSON.parse(read('../src-tauri/tauri.conf.json')).version,v);assert.match(read('../src-tauri/Cargo.toml'),new RegExp('^version = "'+v.replace(/\./g,'\\.')+'"','m'))});
test('ports separated from V1',()=>{const rs=read('../src-tauri/src/app.rs');assert.match(rs,/47617/);assert.match(rs,/19092/);assert.match(rs,/47638/)});
test('brand ClashMimoV1 no red err box',()=>{const vue=read('../src/App.vue');assert.match(vue,/ClashMimoV1/);assert.doesNotMatch(vue,/class="err"/)});

// 检查更新：版本号比对 + GitHub Release 404/新版/最新版判定（假 fetch，不联网）
const _uc = fs.readFileSync(new URL('../src/update-check.js', import.meta.url), 'utf8')
const _extract = (src, name) => { const i = src.indexOf('function ' + name + '('); let d = 0; for (let j = src.indexOf('{', i); j < src.length; j++) { if (src[j] === '{') d++; if (src[j] === '}' && --d === 0) return src.slice(i, j + 1) } }
const _cmp = new Function(_extract(_uc, 'compareVersion') + ';return compareVersion')()
const _check = new Function('compareVersion', 'APP_VERSION', 'return async ' + _extract(_uc, 'checkForUpdate'))(_cmp, '1.0.0')
test('compareVersion', () => { assert.equal(_cmp('1.3.0','1.2.9'),1); assert.equal(_cmp('v2.0.0','2.0.0'),0); assert.equal(_cmp('1.0','1.0.1'),-1) })
test('checkForUpdate no-release 404 honest', async () => { const r = await _check('X','1.0.0', async () => ({ status: 404, ok: false })); assert.equal(r.status,'no-release') })
test('checkForUpdate available picks dmg', async () => { const r = await _check('X','1.0.0', async () => ({ status: 200, ok: true, json: async () => ({ tag_name: 'v1.1.0', html_url: 'h', assets: [{ name: 'a.zip', browser_download_url: 'z' }, { name: 'a.dmg', browser_download_url: 'd' }] }) })); assert.equal(r.status,'available'); assert.equal(r.url,'d') })
test('checkForUpdate latest', async () => { const r = await _check('X','1.0.0', async () => ({ status: 200, ok: true, json: async () => ({ tag_name: 'v1.0.0', assets: [] }) })); assert.equal(r.status,'latest') })

// 2026-12-21 空白页回归：watch(err,...) 不能和 mode 声明挤在一行截断 const，
// 否则 setup 抛 ReferenceError 整页空白（build/语法检查都测不出来，靠渲染测试+此条锁）
test('no watch-truncated const declaration (blank page regression)',()=>{const vue=read('../src/App.vue');assert.doesNotMatch(vue,/watch\(err[^\n]*,\s*mode\s*=/);assert.match(vue,/^const mode = ref\('rule'\)/m)});
test('global error popup + startup self-check in main.js',()=>{const m=read('../src/main.js');assert.match(m,/app\.config\.errorHandler/);assert.match(m,/showGlobalError/);assert.match(m,/global-error-overlay/);assert.match(m,/__CLASHMIMO_V2_SELF_CHECK__/);assert.match(m,/client-error/);assert.match(m,/unhandledrejection/)});

// 节点隐藏规则（2026-12-21 纠正）：代理/TUN 关全显示；开+本轮测过才隐藏 Timeout/慢；
// 内核未起/端口冲突等基础设施失败不进结果、不记 Timeout、不隐藏
import { hiddenStats, hiddenSummary, allHiddenReason, mergeDelayResults, nextTimeoutCounts, testedFromResults } from '../src/node-visibility.js'
const _nodes = ['美国01', '香港01', '日本01', '慢01']
const _ctx = (over = {}) => ({
  hidingEnabled: true,
  tested: new Set(_nodes),
  currentNode: '美国01',
  chain: ['美国01'],
  testing: new Set(),
  delays: { '美国01': 120, '香港01': 0, '日本01': 0, '慢01': 800 },
  timeoutCounts: { '香港01': 2, '日本01': 1 },
  effDelay: n => ({ '美国01': 120, '香港01': 0, '日本01': 0, '慢01': 800 })[n] || 0,
  ...over,
})
test('proxy off: all nodes visible despite history timeout/slow', () => {
  const s = hiddenStats(_nodes, _ctx({ hidingEnabled: false }))
  assert.equal(s.visible, 4); assert.equal(s.hidden, 0); assert.equal(s.allHidden, false)
  assert.equal(hiddenSummary(s), ''); assert.equal(allHiddenReason(s), '')
})
test('proxy on but not yet tested: all visible', () => {
  const s = hiddenStats(_nodes, _ctx({ tested: new Set() }))
  assert.equal(s.visible, 4); assert.equal(s.hidden, 0)
})
test('proxy on + tested: timeout/slow hidden, counts reconcile', () => {
  const s = hiddenStats(_nodes, _ctx())
  assert.equal(s.total, 4); assert.equal(s.visible, 1); assert.equal(s.timeout, 2); assert.equal(s.slow, 1)
  assert.equal(s.visible + s.timeout + s.slow, s.total)
  assert.match(hiddenSummary(s), /已隐藏 3 个（Timeout 2 · >500ms 1）/)
})
test('all hidden: reason shown with counts', () => {
  const s = hiddenStats(['香港01', '慢01'], _ctx({ currentNode: '美国01', chain: [] }))
  assert.equal(s.allHidden, true); assert.equal(s.visible, 0)
  assert.match(allHiddenReason(s), /订阅里有 2 个节点/); assert.match(allHiddenReason(s), /Timeout 1 个/)
  assert.match(allHiddenReason(s), /关掉系统代理\/TUN 可全部显示/)
})
test('infra failure results never write delay/timeout/tested', () => {
  const merged = mergeDelayResults({ '香港01': 90 }, { '香港01': null, '日本01': undefined, '慢01': NaN, '美国01': 'Timeout', '新01': -1 })
  assert.deepEqual(merged, { '香港01': 90 })
  assert.deepEqual(nextTimeoutCounts({ '香港01': 1 }, { '香港01': null, '日本01': NaN }), { '香港01': 1 })
  assert.deepEqual([...testedFromResults(new Set(), { '香港01': null })], [])
  // 真结果照常：测通清零、真 Timeout +1、进 tested
  assert.deepEqual(nextTimeoutCounts({ '香港01': 1 }, { '香港01': 80, '日本01': 0 }), { '日本01': 1 })
  assert.deepEqual([...testedFromResults(new Set(), { '香港01': 80, '日本01': 0 })].sort(), ['日本01', '香港01'])
})
test('App.vue: hiding gated on proxy/TUN + auto test after proxy on', () => {
  const vue = vueAll()
  assert.match(vue, /hidingEnabled: running\.value \|\| tun\.value/)
  assert.match(vue, /tested: testedNodes\.value/)
  assert.match(vue, /autoTestPending = true/)
  assert.match(vue, /testDelay\('全部'\)/)
  assert.match(vue, /已隐藏|hiddenSummary\(pageHidden\)/)
  assert.match(vue, /allHiddenReason\(pageHidden\)/)
})
test('Rust: infra delay failure + single instance, no new dependency', () => {
  const rs = read('../src-tauri/src/app.rs')
  assert.match(rs, /classify_delay_response/)
  assert.match(rs, /未记 Timeout/)
  assert.match(rs, /port_conflict_error/)
  assert.match(rs, /single_instance_gate/)
  assert.match(rs, /47639/)
  assert.doesNotMatch(read('../src-tauri/Cargo.toml'), /single-instance/)
})
test('Rust chunked 按字节解码 + proxies 兜底 + 前端不清空分组（订阅有节点页空回归）', () => {
  const rs = read('../src-tauri/src/app.rs')
  assert.match(rs, /fn decode_chunked\(body: &\[u8\]\)/)
  assert.doesNotMatch(rs, /chars\(\)\.take\(size\)/)
  assert.match(rs, /chunked_chinese_nodes/)
  assert.match(rs, /已回静态节点兜底/)
  const vue = read('../src/App.vue')
  assert.match(vue, /绝不清空已有分组/)
})
test('日志页: 默认最新在上 + core/error/traffic 分工标注 + traffic 时间说明', () => {
  const vue = vueAll()
  assert.match(vue, /logDesc = ref\(true\)/)
  assert.match(vue, /最新在上/)
  assert.match(vue, /core\.log（内核全级别/)
  assert.match(vue, /error\.log（只记错误/)
  assert.match(vue, /traffic\.log（流量，每小时整点追加/)
  assert.match(vue, /trafficLogTimeText/)
  assert.match(vue, /已记到/)
})
test('TUN 临时接管: 关 TUN 前最后学习 + 规则生效 + 系统代理独立不动', () => {
  const rs = read('../src-tauri/src/app.rs')
  assert.match(rs, /fn monitor_tun_learn\(shared: &SharedState, conns: &\[Value\], flush: bool\) -> usize/)
  assert.match(rs, /关 TUN 前先把最后一波连接学完/)
  assert.doesNotMatch(rs, /restore_proxy/)
  assert.doesNotMatch(rs, /已自动恢复系统代理/)
  assert.match(rs, /TUN 与系统代理独立/)
  assert.match(rs, /PROCESS-NAME,\{\},PROXY/)
})
test('开代理内核启动失败: 重试一次+回滚系统代理+开关下方可见错误', () => {
  const rs = read('../src-tauri/src/app.rs')
  const vue = read('../src/App.vue')
  assert.match(rs, /内核启动失败，1 秒后自动重试一次/)
  assert.match(rs, /打开失败已回滚系统代理设置/)
  assert.match(vue, /toggleError/)
  assert.match(vue, /系统代理未指向本软件、网络不受影响/)
})
test('TUN/系统代理开关均不弹确认框（打开系统代理直接接管，禁止 window.confirm/alert）', () => {
  const vue = read('../src/App.vue')
  assert.doesNotMatch(vue, /window\.confirm\(/)
  assert.doesNotMatch(vue, /window\.alert\(/)
  // 2026-12-24：系统代理与 Clash Verge 解耦，不再有冲突确认弹框/askConfirm/接管 force
  assert.doesNotMatch(vue, /askConfirm/)
  const toggleFn = vue.slice(vue.indexOf('async function toggle()'), vue.indexOf('// TUN 直接开关'))
  assert.doesNotMatch(toggleFn, /CONFLICT|askConfirm|toggle-force/)
  assert.match(toggleFn, /call\('toggle', want\)/)
  const tunFn = vue.slice(vue.indexOf('async function toggleTun'), vue.indexOf('// 无感切换'))
  assert.doesNotMatch(tunFn, /askConfirm/, 'TUN 开关不得弹确认框')
  assert.match(tunFn, /call\('tun', want\)/)
  const rs = read('../src-tauri/src/app.rs')
  assert.match(rs, /TUN 开关请求/)
})
test('TUN提权启动禁止nohup（无终端直接退出）+启动互斥防双内核', () => {
  const rs = read('../src-tauri/src/app.rs')
  assert.doesNotMatch(rs, /format!\("nohup /)
  assert.match(rs, /perl -e 'use POSIX qw\(setsid\); setsid\(\); exec @ARGV'/)
  assert.match(rs, /claim_start/)
  assert.match(rs, /启动互斥/)
})
test('首页代理IP卡与内核卡同网格行，上下边框对齐', () => {
  const vue = vueAll()
  assert.match(vue, /p-card p-ip-card/)
  assert.match(vue, /p-card p-kernel-card/)
  assert.match(vue, /\.p-home \.p-kernel-card\{grid-column:1;grid-row:3/)
  assert.match(vue, /\.p-home \.p-ip-card\{grid-column:2;grid-row:3/)
  assert.match(vue, /\.p-home \.p-node-card\{grid-column:2;grid-row:1\/3/)
})
test('TUN特权助手免密：首次装助手，之后sudo -n开/关不再弹密码', () => {
  const rs = read('../src-tauri/src/app.rs')
  assert.match(rs, /PrivilegedHelperTools\/com\.guoyuan\.vueclashmimo\.gptv1\.helper/)
  assert.match(rs, /\/etc\/sudoers\.d\/vueclashmimo-gptv1/)
  assert.match(rs, /NOPASSWD/)
  assert.match(rs, /visudo -cf/)
  assert.match(rs, /ensure_tun_helper/)
  assert.match(rs, /沿用已装 root 内核，不再要求管理员密码/)
  assert.match(rs, /三协议并行读/)
  assert.match(rs, /三协议并行还原\/关闭/)
  assert.match(rs, /fn run_tun_helper[\s\S]*?full\.push\("-n"\)[\s\S]*?full\.push\(TUN_HELPER_PATH\)/) // P0-006：统一 sudo -n 免密封装 + 20 秒硬超时
  assert.match(rs, /run_tun_helper\(&\["start"\]\)/) // v5 无参数启动
  assert.doesNotMatch(rs, /"start",\s*&bin\.to_string_lossy\(\), &dir\.to_string_lossy\(\)/) // 旧助手带路径参数协议已删除
  assert.match(rs, /run_tun_helper\(&\["stop"\]\)/)
  // 助手 v3 加固：只运行 root 属主内核副本、不接收调用方路径参数、配置按 SUDO_USER 推导并校验属主
  assert.match(rs, /TUN_HELPER_KERNEL/)
  assert.match(rs, /VueClashMimoV1\/mihomo/)
  assert.match(rs, /alive_pid/)
  assert.match(rs, /u="\$SUDO_USER"/)
  assert.doesNotMatch(rs, /\*\/mihomo-\*[^\n]*\*\/mihomo/)
  assert.match(rs, /let hv = tun_helper_version\(\)\.ok_or\("无法识别 TUN 特权助手版本/) // 未知协议拒绝猜测版本
})
test('TUN残留内核回收：端口被占先回收再启动，stop等端口释放', () => {
  const rs = read('../src-tauri/src/app.rs')
  assert.match(rs, /fn reclaim_stale_core/)
  assert.match(rs, /fn wait_ports_free/)
  assert.match(rs, /reclaim_stale_core\(shared, &occupied\)/)
  // 助手免密 stop 回收 root TUN 残留；lsof 占用进程须核实本应用 mihomo 才 kill
  assert.match(rs, /"\/usr\/sbin\/lsof"/)
  assert.match(rs, /fn is_own_core_cmdline[\s\S]*?split_once\(" -d "\)[\s\S]*?ends_with\("\/Library\/Application Support\/VueClashMimoV1\/mihomo"\)/)
  assert.match(rs, /!is_own_core_cmdline\(&cmd\)/)
  // stop_core 提权分支等端口释放才返回，防关TUN恢复代理撞冲突
  assert.match(rs, /wait_ports_free\(shared, 5\)/)
  // 19092 TIME_WAIT 误判：bind失败须连接探测，连不上算空闲；回收多轮+KILL；冲突重试
  assert.match(rs, /connect_timeout/)
  assert.match(rs, /TIME_WAIT/)
  assert.match(rs, /"-9"/)
})
test('TUN接管验证+助手装好后绝不回退弹密码', () => {
  const rs = read('../src-tauri/src/app.rs')
  assert.match(rs, /fn verify_tun_takeover/)
  assert.match(rs, /inet 198\.20\.0\.1/)
  assert.doesNotMatch(rs, /inet 198\.18\.0\.1/)
  assert.match(rs, /"fake-ip-range":"198\.20\.0\.1\/16"/)
  assert.match(rs, /interface: \{\}/)
  assert.match(rs, /TUN 已接管数据包/)
  // 只有装助手那一处 osascript 提权；启动/停止/回收残留都不许再弹密码
  assert.equal((rs.match(/with administrator privileges/g) || []).length, 1)
})
test('启动互斥等待者接手启动，不直接报启动中', () => {
  const rs = read('../src-tauri/src/app.rs')
  assert.match(rs, /等待者应接手自己启动/)
  assert.match(rs, /if sh\.runtime\.run\.claim_start\(\) \{\s*\n\s*break;/)
})
test('TUN对标ClashVerge: root内核常驻热重载，关TUN不杀内核', () => {
  const rs = read('../src-tauri/src/app.rs')
  assert.match(rs, /Clash Verge toggle_tun_mode 只 patch enable_tun_mode/)
  assert.match(rs, /sh\.runtime\.run\.tun_hot_reload_only\(sh\.runtime\.core_pid\)/)
  assert.match(rs, /TUN 已关闭（热重载，内核常驻未杀/)
  assert.match(rs, /if was_running && !elevated \{ stop_core\(shared\); \}/)
})
test('TUN失败隔离: 只回滚TUN配置，不杀内核、不动系统代理，关闭需确认路由已撤', () => {
  const rs = read('../src-tauri/src/app.rs')
  // 启动路径验证失败绝不 stop_core（旧写法会把内核停掉，让已开的系统代理指向死端口断网）
  assert.doesNotMatch(rs, /Err\(e\) => \{ stop_core\(shared\); return Err\(e\); \}/)
  assert.match(rs, /Err\(e\) => \{\s*\/\/ 只回滚 TUN 配置，绝不杀内核、不动系统代理/)
  assert.match(rs, /已回滚 TUN 配置，内核保持运行、系统代理未受影响/)
  assert.match(rs, /内核保持运行、系统代理未受影响/)
  // 开失败确保关、关失败恢复开；关闭要等 utun/分流路由真撤掉
  assert.match(rs, /let rollback_to = if on \{ false \} else \{ true \};/)
  assert.match(rs, /if !v4_still && !v6_still \{ removed = true; break; \}/)
  // ensure_core 对 TUN 失败不重试（重试会被“内核已在运行”掩盖成成功）
  assert.match(rs, /e\.contains\("未接管"\)/)
})
test('系统代理开关: 失效的本机冲突端口不算占用；关闭不还原别的软件留下的死快照', () => {
  const rs = read('../src-tauri/src/app.rs')
  assert.match(rs, /fn local_endpoint_alive\(host: &str, port: u16\) -> bool/)
  assert.match(rs, /!is_ours\(x, port\) && local_endpoint_alive\(host, p as u16\)/)
  assert.doesNotMatch(rs, /restore_snapshot|prev_snapshot/)
  assert.match(rs, /previous_proxy_restorable/); assert.match(rs, /接管前原值可还原（启用且非本机死端口）/)
  assert.match(rs, /sh\.ui\.proxy_cache = None; \/\/ 强制重读/)
  assert.match(rs, /Instant::now\(\) \+ Duration::from_secs\(8\)/) // 8 秒预算内关代理与停内核并行
  assert.match(rs, /打开失败已回滚系统代理设置/)
})
test('退出兜底: SIGTERM/SIGINT 也清理系统代理与内核；接管确认不再说还原原设置', () => {
  const rs = read('../src-tauri/src/app.rs')
  assert.match(rs, /libc::signal\(libc::SIGTERM, h\)/)
  assert.match(rs, /libc::signal\(libc::SIGINT, h\)/)
  assert.match(rs, /install_term_cleanup\(shared\.clone\(\)\)/)
  assert.match(rs, /cleanup\(&shared\);\s*\n\s*std::process::exit\(0\)/)
  assert.match(read('../src-tauri/Cargo.toml'), /^libc = "0\.2"$/m)
  const vue = read('../src/App.vue')
  assert.doesNotMatch(vue, /还原原设置|还原旧设置/)
  assert.match(vue, /系统代理未指向本软件、网络不受影响/)
  assert.match(vue, /没有订阅，不能打开系统代理/)
})

test('抄ClashVerge 6条: RunState单一事实源+配置事务+内核常驻+模块拆分+IPC类型化+点测清单', () => {
  const rs = read('../src-tauri/src/app.rs')
  const runstate = read('../src-tauri/src/runstate.rs')
  const cfgtx = read('../src-tauri/src/config_tx.rs')
  const ipc = read('../src-tauri/src/ipc.rs')
  // 1 状态机单一事实源：散落标志位已删
  assert.match(runstate, /enum RunningMode/)
  assert.match(runstate, /should_resident/)
  assert.doesNotMatch(rs, /desired_running|core_starting|core_stopping|core_elevated/)
  assert.match(rs, /runState/)
  // 2 配置事务：校验→原子落盘→热重载→回滚，PUT 只在事务函数里
  assert.match(cfgtx, /commit_atomic/)
  assert.match(cfgtx, /rollback/)
  assert.match(rs, /mihomo -t/)
  assert.match(rs, /fn reload_config_tx/)
  assert.equal((rs.match(/PUT", "\/configs/g) || []).length, 2) // 事务内重载+回滚重载
  // 3 内核常驻：关代理不杀、启动即起、轮询自愈看 RunState
  assert.match(rs, /内核常驻未停/)
  assert.match(rs, /内核常驻，系统代理/)
  assert.match(rs, /should_resident\(has_sub, quitting\)/)
  // 4 模块拆分 + 六页组件
  for (const f of ['HomePage','NodesPage','SubscriptionsPage','RulesPage','LogsPage','SettingsPage','ConfirmDialog'])
    assert.ok(fs.existsSync(new URL('../src/components/'+f+'.vue', import.meta.url)), f)
  // 5 IPC 类型化 + 稳定错误码 + 44 通道表
  assert.match(ipc, /classify_error/)
  assert.match(ipc, /PORT_CONFLICT/)
  assert.match(rs, /known_channel/)
  // 6 真机点测清单
  assert.ok(fs.existsSync(new URL('../docs/真机点测清单.md', import.meta.url)))
})
test('开系统代理立即生效+异步验节点真通，防开关延迟', () => {
  const rs = read('../src-tauri/src/app.rs')
  assert.doesNotMatch(rs, /http:\/\/www\.gstatic\.com/)
  assert.match(rs, /https:\/\/www\.gstatic\.com\/generate_204/)
  assert.match(rs, /let b = set_system_proxy\(shared, true\)\?;[\s\S]*?proxy-verify-after-open[\s\S]*?verify_current_node_or_switch\(&shared2\)/)
  assert.match(rs, /系统代理已开启但真流量验证失败/)
  assert.match(rs, /当前节点真流量不通且无可用节点可切换/)
  assert.doesNotMatch(rs, /未接管系统代理，原代理设置保留/)
  assert.match(rs, /pick_fastest_alive_excluding\(&shared2, &cur\)/)
})

test('proxy IP: resident core queryable, failure visible + retry (not blank forever), stale old result marked',()=>{const vue=vueAll();assert.match(vue,/!coreRunning\.value && !running\.value && !tun\.value/);assert.doesNotMatch(vue,/系统代理\/TUN 未开，内核未运行，不查代理 IP/);assert.match(vue,/ipError\.value='查询失败：'/);assert.match(vue,/ipRetryAt=Date\.now\(\)\+15000/);assert.match(vue,/\(\!ipInfo\.value\?\.ip \|\| ipInfoStale\.value\) && coreRunning\.value/);assert.match(vue,/p-ip-error/);
  // 2026-12-31 v1.0.3：有旧 IP 时失败/切节点/过期缓存要标「旧结果」，并允许 15 秒后自动重试（旧写法 ipInfo 存在就 return/不再重试）
  assert.match(vue,/ipInfoStale = ref\(false\)/);assert.match(vue,/ipInfoNode !== node/);assert.match(vue,/ipInfo\.value\?\.ip && \!ipError\.value && \!ipInfoStale\.value && lastIpQueriedNode === currentNode\.value/);assert.match(vue,/ipInfo\.value\?\.ip\) \{ ipInfoStale\.value=true; ipError\.value='查询失败：'/);assert.match(vue,/IP_CACHE_FRESH_MS/);assert.match(vue,/ip-stale-tag/);assert.match(vue,/更新于 \{\{ ipInfoAt \}\}/)});
test('CV逐行对照: 助手已装恒root常驻，TUN开关不换内核；助手v2认领/停残留', () => {
  const rs = read('../src-tauri/src/app.rs')
  // CV lifecycle startup_decision: Service Ready => Service（与TUN无关）
  assert.match(rs, /let mut use_elevated = cfg!\(target_os = "macos"\) && \(tun \|\| helper_status\.is_some\(\)\)/)
  assert.match(rs, /if !tun \{[\s\S]*?installed_hash\.eq_ignore_ascii_case\(current_hash\)/)
  assert.doesNotMatch(rs, /if tun && cfg!\(target_os = "macos"\) \{\s*\n\s*let log = core_log_file/)
  // 认领残留后热重载同步配置
  assert.match(rs, /认领的残留 root 内核还跑着旧配置/)
  // 助手v3: pidfile丢失也能scan认领/stop，只认 root 属主且含本应用配置目录的 mihomo
  assert.match(rs, /helper v5/)
  assert.match(rs, /shasum -a 256/)
  assert.match(rs, /scan_pids\(\)/)
  assert.doesNotMatch(rs, /\$2 == 0 && \$0 ~ \/VueClashMimoV1/) // 子串认领已删，改精确锚定
})

test('三者独立对标CV: 内核打开起退出停，TUN/系统代理互不读写', () => {
  const rs = read('../src-tauri/src/app.rs')
  const runstate = read('../src-tauri/src/runstate.rs')
  // CV: feat/proxy.rs 两开关各 patch 一字段; effects Tun=>ClashConfig, SystemProxy 独立
  assert.match(runstate, /pub fn should_resident\(&self, _has_sub: bool, quitting: bool\) -> bool \{\s*!quitting/)
  assert.match(rs, /内核以直连空配置常驻/)
  assert.match(rs, /删光订阅只热重载空配置，不杀内核、不动两开关/)
  assert.doesNotMatch(rs, /stop_system_proxy_only\(shared\); stop_core\(shared\); \}/)
  // TUN 通道内不许写系统代理
  const tun = rs.slice(rs.indexOf('"tun" => {'), rs.indexOf('"mode" => {'))
  assert.doesNotMatch(tun, /set_system_proxy/)
  assert.doesNotMatch(tun, /desired_proxy = true/)
  // 退出才停内核: cleanup 是唯一 stop_core 的退出路径
  assert.match(rs, /fn cleanup\(shared: &SharedState\)/)
})

test('热更新不读桌面不弹TCC权限框: hot_dist_dir在数据目录', () => {
  const rs = read('../src-tauri/src/app.rs')
  // 桌面是 TCC 保护目录，adhoc 签名每次打包身份变，读桌面每次启动弹权限框
  assert.doesNotMatch(rs, /join\("Desktop"\)/)
  assert.match(rs.slice(rs.indexOf('fn hot_dist_dir')), /data_dir\(\)\.join\("renderer-dist"\)/)
  // CARGO_MANIFEST_DIR 是编译机源码路径(=~/Desktop/VueClashMimoV1/src-tauri)，
  // core_bin/geo 无条件 exists() 探它=每次启动弹访问桌面。只许 debug 门控
  assert.match(rs, /#\[cfg\(debug_assertions\)\]\nfn dev_core_dir/)
  assert.match(rs, /#\[cfg\(not\(debug_assertions\)\)\]\nfn dev_core_dir\(\) -> Option<PathBuf> \{ None \}/)
  assert.equal((rs.match(/CARGO_MANIFEST_DIR/g) || []).length, 2) // 注释1+debug函数1，release零引用
  const coreBin = rs.slice(rs.indexOf('fn core_bin'), rs.indexOf('fn write_config'))
  assert.doesNotMatch(coreBin, /CARGO_MANIFEST_DIR/)
  assert.match(coreBin, /resource_dir\(\)/)
})

test('首页当前节点/代理IP右侧空白减小: 右列1.32fr不再1.75fr', () => {
  const vue = vueAll()
  assert.match(vue, /grid-template-columns:minmax\(300px,1\.18fr\) minmax\(0,1\.32fr\)/)
  assert.doesNotMatch(vue, /grid-template-rows:minmax\(0,1\.15fr\)[^\n]*1\.75fr/)
})

test('查IP启动竞态: 内核没起先ensure等拉起，不报内核未运行假失败', () => {
  const rs = read('../src-tauri/src/app.rs')
  const fn = rs.slice(rs.indexOf('fn proxy_info'), rs.indexOf('fn proxy_info') + 1200)
  assert.match(fn, /if let Err\(e\) = ensure_core\(shared\)/)
  assert.match(fn, /内核未运行且自动拉起失败/)
  assert.doesNotMatch(rs, /不为查 IP 另起内核/)
})

test('六页系统性紧凑: 字号/间距/行高收一档且不破对齐与列宽', () => {
  const vue = vueAll()
  const i = vue.indexOf('六页系统性紧凑')
  assert.ok(i > vue.indexOf('1.32fr'), '紧凑块必须在首页列宽块之后')
  const css = vue.slice(i)
  assert.match(css, /body\{font-size:14px;line-height:1\.4\}/)
  assert.match(css, /\.page-head\{flex-basis:46px;padding:0 14px\}/)
  assert.match(css, /\.page-body\{padding:6px 8px\}/)
  assert.match(css, /\.p-aside nav button\{[^}]*min-height:38px[^}]*font-size:15px\}/)
  assert.match(css, /\.switch\{width:42px;height:25px\}/)
  assert.match(css, /\.node\{height:48px/)
  assert.match(css, /\.rule-row\{[^}]*min-height:36px/)
  assert.match(css, /\.setting-row\{padding:4px 7px/)
  assert.match(css, /@media\(max-width:960px\)\{[\s\S]*\.p-brand-text b\{font-size:12px\}/)
  // 延迟浅色与 IP/内核同行对齐不动
  assert.match(vue, /\.delay\.g1\{color:#3F6212;background:#ECFCCB\}/)
  assert.match(vue, /\.p-home \.p-ip-card\{grid-column:2;grid-row:3/)
  assert.match(vue, /\.p-home \.p-kernel-card\{grid-column:1;grid-row:3/)
})

test('12:02真机四项: TUN分流路由验证/换节点落盘+root日志尾随/真流量接管验证/看门狗不抢回', () => {
  const rs = read('../src-tauri/src/app.rs')
  // TUN: macOS auto-route 分流路由走 utun、default 仍走 en1，只认 default 永远验不过；
  // 排除 127/8 时拆成 1、2/7、4/6…多条（12:14 真机实测），只认 0/1+128.0/1 两条也误杀，
  // 判定按覆盖面 >=90% + route get 8.8.8.8 界面
  assert.match(rs, /fn tun_takeover_iface/)
  assert.match(rs, /covered \* 10 >= \(1u64 << 32\) \* 9/)
  assert.match(rs, /"get", "8\.8\.8\.8"/)
  assert.doesNotMatch(rs, /half_low && half_high/)
  assert.match(rs, /tun_takeover_split_routes/)
  assert.doesNotMatch(rs, /无 198\.19\.0\.1 的 utun 或默认路由未走 utun/)
  // 自动切换落盘，重启不选回死节点
  const pick = rs.slice(rs.indexOf('fn pick_fastest_alive_excluding'), rs.indexOf('fn maybe_switch_on_timeout'))
  assert.match(pick, /o\.insert\("selectedNode"\.into\(\), json!\(name\)\)/)
  assert.match(pick, /persist_after_unlock\(shared, sh, "background-or-best-effort state update"\)/) // P0-001：先放 Shared 锁再落盘
  // root 内核日志直写文件：轮询尾随 core.log 查 dial 超时；查 IP 失败也触发换节点
  assert.match(rs, /fn tail_core_log_for_dial_timeout/)
  assert.match(rs, /tail_core_log_for_dial_timeout\(&shared\)/)
  assert.match(rs, /fn trigger_node_switch/)
  const pi = rs.slice(rs.indexOf('fn proxy_info'), rs.indexOf('// ---- 硬件信息'))
  assert.match(pi, /trigger_node_switch\(shared\)/)
  // 接管前真流量验证：查出口 IP，不只看 gstatic 测速
  const verify = rs.slice(rs.indexOf('fn verify_current_node_or_switch'), rs.indexOf('fn start_all'))
  assert.match(verify, /query_proxy_ip_once\(ip_port\)/)
  assert.doesNotMatch(verify, /delay_one_result/)
  // 看门狗与 Clash Verge 等互斥：其他软件占用（系统代理/TUN）时让出、不抢回、不杀内核
  assert.doesNotMatch(rs, /系统代理被关闭，自动恢复/)
  assert.doesNotMatch(rs, /已按开关状态重新接管回/)
  assert.match(rs, /检测到其他代理软件占用（\{\}），本软件互斥让出/)
  // root 内核存活真检查，不只看 pid 记录
  assert.match(rs, /Operation not permitted/)
})

test('2026-12-23 全量扫描修复回归: 原子state/脏规则跳过/写配置先验内核/关代理只关ours/退避/并行退出/热更新限流/内核配置保护/首页最小窗两列', () => {
  const rs = read('../src-tauri/src/app.rs')
  // P0 state.json 原子写 + .bak 恢复
  const store = read('../src-tauri/src/state_store.rs')
  assert.match(store, /SAVE_SEQ: AtomicU64/)
  assert.match(store, /state\.json\.tmp-\{\}-\{\}/)
  assert.match(store, /file\.sync_all\(\)\?/)
  assert.match(store, /json\.bak/)
  assert.match(rs, /已从备份 \{\} 恢复/)
  // P1 订阅脏规则（缺策略段）跳过，不再拼成 DOMAIN,PROXY；逻辑规则按括号深度拆
  assert.match(rs, /fn split_top_level\(s: &str\) -> Vec<String>/)
  assert.match(rs, /if parts\.len\(\) < 3 \{ continue; \}/)
  // P1 sidecar 日志管道空行不退出线程
  assert.match(rs, /Ok\(l\) => \{ if !l\.is_empty\(\) \{ push_log\(&shared2, &l\); \} \}/)
  // P1 自动拉起退避（连续失败次数 + 下次时间）
  assert.match(rs, /restart_fails: u32/)
  assert.match(rs, /restart_next_at: i64/)
  assert.match(rs, /1000i64 << sh\.runtime\.restart_fails\.min\(6\)/)
  assert.match(rs, /300_000/)
  // P1 关闭系统代理只关指向本软件的 (服务,协议)（2026-12-25 起进一步收紧：只按 ProxyLease 租约服务）
  assert.match(rs, /关闭只处理“指向本软件端口”的 \(服务, 协议\)/)
  assert.match(rs, /let Some\(lease\) = lease else/)
  assert.match(rs, /run_cmd\("networksetup", &\[off_cmd, &svc, "off"\]\)/)
  // P1 cleanup 并行：关代理与停内核互不阻塞
  assert.match(rs, /stop_system_proxy_only\(&shared2\); let _ = tx\.send/);
  assert.match(rs, /stop_core\(&shared3\); let _ = tx2\.send/)
  // P1 V1 种子下载后竞态热重载
  assert.match(rs, /if downloaded && core_running\(&s3\)/)
  // P2 write_config 二进制不存在直接报错不提交
  assert.match(rs, /找不到 mihomo 内核文件（配置未提交）/)
  // P2 save_kernel_config 保护控制口/listeners 与 tun.enable
  assert.match(rs, /由应用统一管理，不能修改（未保存）/)
  assert.match(rs, /TUN 开关请用首页「TUN 模式」切换/)
  // P2 热更新服务器限流/限行/写超时
  assert.match(rs, /static HOT_CONNS: std::sync::atomic::AtomicUsize/)
  assert.match(rs, /fn read_line_limited/)
  assert.match(rs, /set_write_timeout\(Some\(Duration::from_secs\(5\)\)\)/)
  // P2 单实例握手随机 nonce
  assert.match(rs, /fn single_nonce\(\) -> String/)
  assert.match(rs, /is_focus_response\(&buf, &nonce\)/)
  // P2 终端 rc：不存在且关闭跳过、循环清全部标记、备份+原子写
  assert.match(rs, /if !on && !existed \{ continue; \}/)
  assert.match(rs, /if existed \{ let _ = std::fs::copy\(&target, PathBuf::from\(format!\("\{\}\.vueclashmimo-gptv1\.bak", target\.display\(\)\)\)\); \}/)
  // 性能：core_running 直接 libc::kill 探活
  assert.match(rs, /libc::kill\(pid as libc::pid_t, 0\)/)
  // UI：最小窗 880 仍两列首页
  const vue = vueAll()
  assert.match(vue, /@media \(min-width:760px\) and \(max-width:960px\)/)
  assert.match(vue, /最小窗首页两列/)
  assert.match(vue, /\.p-home-cols\{display:grid;grid-template-columns:minmax\(0,1\.05fr\) minmax\(0,1fr\)/)
})
test('2026-12-24 核心三件事: 热重载保留所选节点/系统代理互斥拒绝与IP同路径/系统代理+TUN+内核互不联动', () => {
  const rs = read('../src-tauri/src/app.rs')
  const vue = read('../src/App.vue')
  // 1) 每次 PUT /configs 热重载后立刻按 state 重新落节点选择（否则 Selector 重置成第一个节点：
  //    系统代理仍开着却走了死节点→打不开网，查 IP 与所选节点不一致；TUN 开关热重载同理）
  assert.match(rs, /Ok\(_\) => \{ apply_selection\(shared\); Ok\(\(\)\) \}/)
  assert.match(rs, /apply_selection\(shared\);\s*\n\s*push_log\(shared, &format!\("level=error 配置热重载失败/)
  const apply = rs.slice(rs.indexOf('fn apply_selection'), rs.indexOf('fn port_free'))
  assert.match(apply, /热重载后 Selector 会回到配置里的第一个成员/)
  assert.match(apply, /PUT", "\/proxies\/GLOBAL"/)
  assert.match(apply, /PUT", "\/proxies\/PROXY"/)
  assert.match(apply, /member\(&grp, &node\)/)
  assert.match(apply, /eq_ignore_ascii_case\("Selector"\)/)
  // 智能分组内切节点落盘；切模式后重新应用 PROXY/GLOBAL 选择
  assert.match(rs, /智能分组内切节点也要落盘/)
  assert.match(rs, /apply_selection\(shared\); \/\/ 全局=GLOBAL→PROXY→所选节点/)
  // 2) 查 IP 与接管前验证都走系统代理同一 mixed 端口：规则/全局=所选节点出口，直连=本地出口
  const verify = rs.slice(rs.indexOf('fn verify_current_node_or_switch'), rs.indexOf('fn start_all'))
  assert.match(verify, /let ip_port = state_port\(shared\) as u16;/)
  assert.doesNotMatch(verify, /ip_check_port/)
  const pi = rs.slice(rs.indexOf('fn proxy_info'), rs.indexOf('// ---- 硬件信息'))
  assert.match(pi, /let port = state_port\(shared\) as u16;/)
  assert.doesNotMatch(pi, /ip_check_port/)
  // 3) 打开系统代理与 Clash Verge 等其他代理软件互斥：对方占用时直接拒绝并保持原样，不抢不弹框
  const startAll = rs.slice(rs.indexOf('fn start_all'), rs.indexOf('fn monitor_tun_learn'))
  assert.doesNotMatch(startAll, /CONFLICT:|另一个代理软件正在管网络|另一个代理软件正在管/)
  assert.doesNotMatch(startAll, /if !force && !sibling_only/)
  assert.match(startAll, /if let Some\(other\) = foreign_occupancy\(shared\)/)
  assert.match(startAll, /本软件与它互斥、不能同时打开/)
  assert.match(startAll, /level=warning 打开系统代理已拒绝/)
  assert.doesNotMatch(rs, /CONFLICT:/)
  assert.doesNotMatch(vue, /CONFLICT:/)
  // 4) 系统代理开关不碰 TUN 状态；TUN 分支不碰系统代理（关 TUN 只清终端注入，系统代理仍开时保留）；内核生命周期只跟 App 启动/退出
  assert.doesNotMatch(startAll, /insert\("tun"|run\.tun\s*=/)
  const stopProxy = rs.slice(rs.indexOf('fn stop_system_proxy_only'), rs.indexOf('fn require_subscription'))
  assert.doesNotMatch(stopProxy, /insert\("tun"|run\.tun\s*=|stop_core\(/)
  const tunBranch = rs.slice(rs.indexOf('"tun" => {'), rs.indexOf('"mode" => {'))
  assert.doesNotMatch(tunBranch, /set_system_proxy|start_all\(|stop_system_proxy_only|set_terminal_env\(shared, true\)/)
  assert.match(tunBranch, /clear_terminal_env_unless_proxy_active/)
  assert.match(tunBranch, /TUN 与系统代理独立/)
  // 内核启动/停止只在 App setup/退出清理与异常自愈，不由系统代理或 TUN 开关触发（首次装助手升级 root 内核除外）
  const cleanup = rs.slice(rs.indexOf('fn cleanup(shared:'))
  assert.match(cleanup, /stop_core\(&shared3\)/)
  assert.match(rs, /run\.should_resident\(has_sub, quitting\)/)
  // 前端两个开关各自发自己的通道，互不调用
  const toggleFn = vue.slice(vue.indexOf('async function toggle()'), vue.indexOf('// TUN 直接开关'))
  assert.doesNotMatch(toggleFn, /toggleTun|'tun'/)
  const tunFn = vue.slice(vue.indexOf('async function toggleTun'), vue.indexOf('// 无感切换'))
  assert.doesNotMatch(tunFn, /call\('toggle'|'toggle'|set_system_proxy/)
})
test('2026-12-25 代理互斥规范: 只操作主用服务/ProxyLease/状态机/外部释放不自动恢复/诊断清理', () => {
  const rs = read('../src-tauri/src/app.rs')
  const runstate = read('../src-tauri/src/runstate.rs')
  const cfgtx = read('../src-tauri/src/config_tx.rs')
  const vue = read('../src/App.vue')
  const home = read('../src/components/HomePage.vue')

  // 1) 状态机：Off/Starting/Active/Yielded/Failed 单一事实源，desired_proxy 布尔字段已删
  assert.match(runstate, /pub enum ProxyState \{[\s\S]*?Off,[\s\S]*?Starting,[\s\S]*?Active,[\s\S]*?Yielded,[\s\S]*?Failed,/)
  assert.doesNotMatch(runstate, /pub desired_proxy: bool/)
  assert.doesNotMatch(rs, /desired_proxy\s*=/)
  assert.doesNotMatch(rs, /we_set_proxy/)
  assert.match(runstate, /pub fn desired_proxy\(&self\) -> bool \{\s*matches!\(self\.proxy_state, ProxyState::Active \| ProxyState::Starting\)/)
  assert.match(runstate, /pub fn begin_proxy_start\(&mut self\)/)
  assert.match(runstate, /pub fn mark_proxy_active\(&mut self, service: Option<String>\)/)
  assert.match(runstate, /pub fn mark_proxy_yielded\(&mut self, reason: impl Into<String>\)/)
  assert.match(runstate, /pub fn mark_proxy_off\(&mut self\)/)
  assert.match(runstate, /pub fn mark_proxy_failed\(&mut self, reason: impl Into<String>\)/)
  assert.match(runstate, /pub fn mark_external_released\(&mut self\)/)
  assert.match(runstate, /manual_required/)
  assert.match(runstate, /"proxyState": self\.proxy_state\.as_str\(\)/)
  assert.match(runstate, /"externalReleased": self\.proxy_external_released/)
  // 外部释放只置提示标记，绝不改回 Active/Starting
  const rel = runstate.slice(runstate.indexOf('pub fn mark_external_released'), runstate.indexOf('pub fn snapshot'))
  assert.doesNotMatch(rel, /self\.proxy_state\s*=\s*ProxyState::(Active|Starting)/)
  assert.match(rel, /ProxyState::Yielded/)
  assert.match(rel, /self\.proxy_external_released\s*=\s*true/)

  // 2) ProxyLease：记录 V2 实际写入的服务/host/port/generation/协议项
  assert.match(rs, /struct ProxyLease \{[\s\S]*?service: String,[\s\S]*?host: String,[\s\S]*?port: u16,[\s\S]*?generation: u64,[\s\S]*?web: bool,[\s\S]*?secure: bool,[\s\S]*?socks: bool,/)
  assert.match(rs, /fn from_state\(service: String, host: String, port: u16, generation: u64, st: &Value\) -> Self/)
  assert.match(rs, /fn has\(&self, kind: &str\) -> bool/)
  assert.match(rs, /fn any\(&self\) -> bool \{ self\.web \|\| self\.secure \|\| self\.socks \}/)
  assert.match(rs, /proxy_lease: Option<ProxyLease>/)
  assert.match(rs, /fn kind_ours\(st: &Value, kind: &str, port: u64\) -> bool/)
  assert.match(rs, /fn release_lease_entries\(lease: &ProxyLease\) -> Result<\(\), String>/)
  assert.match(rs, /fn rollback_written_service\(svc: &str, kinds: &\[&'static str\], port: u64, previous: &Value\)/)
  // 租约只在回读成功且指向本软件端口后写入
  const ssp = rs.slice(rs.indexOf('fn set_system_proxy('), rs.indexOf("const MARK: &str"))
  assert.match(ssp, /let all_ours = \["web", "secure", "socks"\]\.iter\(\)\.all\(\|k\| kind_ours\(&after, k, port\)\)/)
  assert.match(ssp, /ProxyLease::from_state\(svc0\.clone\(\), "127\.0\.0\.1"\.into\(\), port as u16, gen, &after\)/)
  assert.match(ssp, /shared\.lock_runtime\(\)\.proxy_lease = Some\(lease\)/) // P0-002：统一 lock_bg 取锁

  // 3) P0 开启：强制实时主用服务；不遍历 mac_services；写前写后确认；变化则回滚
  assert.match(rs, /fn active_service_name_fresh\(\) -> Option<String>/)
  assert.match(rs, /fn service_proxy_state_raw\(svc: &str\) -> Value/)
  assert.match(rs, /fn active_proxy_state_fresh\(\) -> Value/)
  assert.match(ssp, /let Some\(svc0\) = active_service_name_fresh\(\) else \{/)
  assert.match(ssp, /无法识别当前主用网络服务，未修改任何系统代理设置（不回退为操作全部服务）/)
  assert.match(ssp, /run_cmd\("networksetup", &\[set_proxy, &svc0, "127\.0\.0\.1", &ps\]\)/)
  assert.match(ssp, /主用网络服务在操作期间发生变化/)
  assert.match(ssp, /主用网络服务在写入过程中发生变化/)
  assert.match(ssp, /rollback_written_service\(&svc0, &wrote_kinds, port, &previous\)/)
  assert.doesNotMatch(ssp, /mac_services\(\)/)
  // 开启前若主用服务已有外部活代理 → 拒绝且不覆盖（已写入本次的会先回滚）
  assert.match(ssp, /if !live\.is_empty\(\) \{\s*rollback_written_service\(&svc0, &wrote_kinds, port, &previous\);\s*return Err\(format!\("当前主用服务 \{\} 正被其他代理软件占用/)

  // 4) P1 关闭：只按租约服务/协议，且仅当前仍指向本软件端口才关；CV 写的 7897 不动
  assert.match(ssp, /let lease = shared\.lock_runtime\(\)\.proxy_lease\.clone\(\)/) // P0-002：统一 lock_bg 取锁
  assert.match(ssp, /let Some\(lease\) = lease else \{\s*return Ok\("未持有系统代理租约，未修改任何网络服务"/)
  assert.match(ssp, /let before = service_proxy_state_raw\(&svc\)/)
  assert.match(rs, /if !lease\.has\(kind\) \|\| !kind_ours\(&st, kind, lp\) \{ continue; \}/); assert.match(ssp, /lease\.has\(k\) && kind_ours\(&before, k, lp\)/)
  assert.match(ssp, /已被 Clash Verge 改为 7897 的保持不动/)
  // 日常生活开关不清理旧版残留；诊断只读扫描 + 用户确认清理是独立通道
  assert.match(rs, /fn scan_proxy_leftovers\(shared: &SharedState\) -> Value/)
  assert.match(rs, /fn cleanup_proxy_leftovers\(shared: &SharedState, arg: &Value\) -> Result<Value, String>/)
  assert.match(rs, /"proxy-leftovers" => Ok\(scan_proxy_leftovers\(shared\)\)/)
  assert.match(read('../src-tauri/src/ipc.rs'), /"proxy-leftovers"/)
  assert.match(read('../src-tauri/src/ipc.rs'), /"cleanup-proxy-leftovers"/, '新通道必须登记进 ipc 白名单，否则 dispatch 报未知接口')
  assert.match(rs, /"cleanup-proxy-leftovers" => cleanup_proxy_leftovers\(shared, arg\)/)
  assert.match(rs, /未指定要清理的网络服务（先检测并向用户展示，再由用户确认清理）/)
  assert.match(rs, /for svc in mac_services\(\) \{/)
  const clean = rs.slice(rs.indexOf('fn cleanup_proxy_leftovers'), rs.indexOf('// 端口/内核配置变化后'))
  assert.match(clean, /if lease_svc\.as_deref\(\) == Some\(svc\.as_str\(\)\) \|\| active\.as_deref\(\) == Some\(svc\.as_str\(\)\) \{ continue; \}/)
  assert.match(clean, /if kind_ours\(&st, kind, port\) \{/)
  assert.match(clean, /已按用户确认清理旧版代理残留/)

  // 5) P1 冲突检测统一只看主用服务；主用未知不回退全服务
  assert.match(rs, /enum ProxyOwner \{ Ours, Off, Other\(String\), Unknown \}/)
  assert.match(rs, /fn proxy_owner\(states: &Value, port: u64\) -> ProxyOwner/)
  assert.match(rs, /fn proxy_is_ours\(states: &Value, port: u64\) -> bool/)
  assert.match(rs, /if let Some\(svc\) = detect_active_service\(\) \{\s*json!\(\[service_proxy_state_raw\(&svc\)\]\)/)
  assert.match(rs, /fn detect_active_service\(\) -> Option<String>/)
  assert.match(rs, /"\/sbin\/route", &\["-n", "get", "default"\]/)
  assert.match(rs, /"-listnetworkserviceorder"/)
  // 识别失败时 active_proxy_state_fresh 返回空数组（不静默扫描全部服务）
  assert.match(rs, /fn active_proxy_state_fresh\(\) -> Value \{[\s\S]*?json!\(\[\]\)/)

  // 6) P1 缓存：普通 UI 5 秒缓存，关键操作强制刷新
  assert.match(rs, /static ACTIVE_SERVICE_CACHE: Mutex<Option<\(i64, Option<String>\)>>/)
  assert.match(rs, /fn active_service_name\(\) -> Option<String> \{[\s\S]*?if now_ms\(\) - t < 5000 \{ return v\.clone\(\); \}/)
  assert.match(rs, /fn active_service_name_fresh\(\) -> Option<String> \{\s*let pick = detect_active_service\(\);/)
  assert.match(ssp, /active_service_name_fresh\(\)/)
  assert.match(rs, /fn foreign_occupancy\(shared: &SharedState\) -> Option<String> \{\s*let port = state_port\(shared\);\s*let states = active_proxy_state_fresh\(\);/)

  // 7) P1 看门狗：5 秒只读检测；外部占用让出；外部释放只提示保持 Yielded；绝不自动恢复/杀进程/改 7897
  assert.match(rs, /fn foreign_occupancy\(shared: &SharedState\) -> Option<String>/)
  assert.match(rs, /其他代理软件正在使用系统代理/)
  assert.match(rs, /其他代理软件的 TUN 正在接管流量/)
  const wd = rs.slice(rs.indexOf('fn watchdog_loop'), rs.indexOf('// ---- 订阅下载'))
  assert.match(wd, /Duration::from_secs\(5\)/)
  assert.match(wd, /let states = active_proxy_state_fresh\(\);/)
  assert.match(wd, /let ftun = foreign_tun_takeover_system\(\);/)
  assert.match(wd, /sh\.runtime\.run\.mark_proxy_yielded\(what\.clone\(\)\)/)
  assert.match(wd, /检测到其他代理软件占用（\{\}），本软件互斥让出/)
  assert.match(wd, /sh\.runtime\.run\.mark_external_released\(\)/)
  assert.match(wd, /外部代理已释放，本软件保持已让出、不自动恢复；请手动点击「系统代理」开启/)
  // 看门狗严格只读：绝不调用 set_system_proxy（开或关都不行）、不直接跑 networksetup 写命令、不抢回/不杀进程
  assert.doesNotMatch(wd, /set_system_proxy\s*\(/)
  assert.doesNotMatch(wd, /run_cmd\s*\(/)
  assert.doesNotMatch(wd, /getwebproxystate|setwebproxy|setsecurewebproxy|setsocksfirewallproxy/)
  assert.doesNotMatch(wd, /start_all\(/)
  assert.doesNotMatch(wd, /proxy_reassert_at/)
  assert.doesNotMatch(wd, /pkill|killall|kill\(/)
  assert.doesNotMatch(wd, /"7897"|:7897/)
  assert.match(wd, /看门狗严格只读，绝不写 Wi-Fi 系统代理配置/)
  assert.match(wd, /看门狗只读不动系统代理配置、不抢不清理/)
  assert.match(wd, /sh\.runtime\.proxy_lease = None; \/\/ 只作废内部租约记录，不调用任何 networksetup 写操作/)
  assert.match(wd, /o\.insert\("tun"\.into\(\), json!\(false\)\)/)
  const wdRel = wd.slice(wd.indexOf('// 外部代理已释放'), wd.indexOf('if !active_known'))
  assert.match(wdRel, /mark_external_released\(\)[\s\S]*?continue;/)
  assert.doesNotMatch(wdRel, /set_system_proxy|set_terminal_env\(&shared, true\)|mark_proxy_active|start_all/)
  // 开启入口：只有用户手动点击 start_all 才从 Yielded → Starting 并重新做完整冲突检查
  const startAll = rs.slice(rs.indexOf('fn start_all'), rs.indexOf('fn monitor_tun_learn'))
  assert.match(startAll, /sh\.runtime\.run\.begin_proxy_start\(\)/)
  assert.match(startAll, /if active_service_name_fresh\(\)\.is_none\(\) \{/)
  assert.match(startAll, /if let Some\(other\) = foreign_occupancy\(shared\) \{/)
  assert.match(startAll, /sh\.runtime\.run\.mark_proxy_yielded\(msg\.clone\(\)\)/)
  assert.match(startAll, /本软件与它互斥、不能同时打开，本次未改动任何系统代理设置/)
  assert.match(startAll, /level=warning 打开系统代理已拒绝/)
  assert.match(startAll, /proxy-verify-after-open/)
  assert.match(startAll, /let b = set_system_proxy\(shared, true\)\?;/)
  assert.match(startAll, /if lease_exists \{ let _ = set_system_proxy\(shared, false\); \}/)
  assert.match(startAll, /mark_proxy_active\(svc\)/)
  assert.doesNotMatch(startAll, /CONFLICT:/)
  assert.doesNotMatch(startAll, /insert\("tun"|run\.tun\s*=/)
  const stopProxy = rs.slice(rs.indexOf('fn stop_system_proxy_only'), rs.indexOf('fn require_subscription'))
  assert.doesNotMatch(stopProxy, /insert\("tun"|run\.tun\s*=|stop_core\(/)
  assert.match(stopProxy, /内核常驻未停/)
  const tunBranch = rs.slice(rs.indexOf('"tun" => {'), rs.indexOf('"mode" => {'))
  assert.doesNotMatch(tunBranch, /set_system_proxy|start_all\(|stop_system_proxy_only|set_terminal_env\(shared, true\)/)
  assert.match(tunBranch, /clear_terminal_env_unless_proxy_active/)
  assert.match(tunBranch, /TUN 与系统代理独立/)

  // 8) P1 TUN 检测增强：IPv4 覆盖 + IPv6 路由/接口 + VPN 归属 + 进程归属
  assert.match(rs, /fn foreign_tun_takeover\(ifconfig: &str, netstat4: &str, netstat6: &str, route4_default: &str,/)
  assert.match(rs, /fn foreign_tun_takeover_system\(\) -> Option<String>/)
  assert.match(rs, /"\/usr\/sbin\/netstat", &\["-rn", "-f", "inet6"\]/)
  assert.match(rs, /"get", "2001:4860:4860::8888"/)
  assert.match(rs, /"\/usr\/sbin\/scutil", &\["--nc", "list"\]/)
  assert.match(rs, /vpn_connected/)
  assert.match(rs, /other_proxy_running/)
  assert.match(rs, /verge-mihomo/)
  assert.match(rs, /inet6 /)
  assert.match(rs, /未知 utun，按外部接管处理/)
  assert.match(rs, /fn foreign_tun_takeover_system\(\) -> Option<String>/)
  assert.match(rs, /TUN 未开启：\{\}。本软件与它互斥、不能同时打开/)
  assert.match(rs, /level=warning 开启 TUN 已拒绝/)
  assert.match(rs, /TUN 未开启：无法识别当前主用网络服务，未改动 TUN 与系统代理设置/)

  // 9) state 接口 & 前端：只展示后端状态，不自判所有权；外部释放提示手动开启；失败原因可见
  assert.match(rs, /let system_on = proxy_is_ours\(&states, port\);/)
  assert.match(rs, /out\.insert\("systemProxyOwner"\.into\(\)/)
  assert.match(rs, /out\.insert\("systemProxyOther"\.into\(\)/)
  assert.match(rs, /out\.insert\("activeServiceNow"\.into\(\)/)
  // P0-001：state 分支锁内只取快照（run.snapshot），拼装 out 在锁外
  assert.match(rs, /let run_snap = sh\.runtime\.run\.snapshot_with\(running, system_on\);/) // 锁内取 runState 快照
  assert.match(rs, /out\.insert\("runState"\.into\(\), run_snap\);/) // 锁外拼装
  assert.match(vue, /proxyOther\.value = s\.systemProxyOwner === 'other'/)
  assert.match(vue, /proxyState\.value = s\.runState\?\.proxyState/)
  assert.match(vue, /externalReleased\.value = !!s\.runState\?\.externalReleased/)
  assert.match(vue, /activeService\.value = s\.activeServiceNow/)
  assert.match(home, /外部代理已释放，V2 未自动恢复，请手动点击开启。/)
  assert.match(home, /当前主用服务：/)
  assert.match(home, /系统代理归属：/)
  assert.match(home, /V2 状态：/)
  assert.match(home, /本软件与它互斥未抢占/)
  assert.match(read('../src/components/SettingsPage.vue'), /旧版代理残留诊断/)
  assert.match(read('../src/components/SettingsPage.vue'), /确认清理/)
  assert.match(vue, /call\('proxy-leftovers'\)/)
  assert.match(vue, /call\('cleanup-proxy-leftovers', \{ services:/)
  assert.match(home, /proxyOwnerText/)
  assert.match(home, /proxyStateText/)
  const toggleFn = vue.slice(vue.indexOf('async function toggle()'), vue.indexOf('// TUN 直接开关'))
  assert.match(toggleFn, /call\('toggle', want\)/)
  assert.doesNotMatch(toggleFn, /systemProxyOwner|proxyOwner\s*===/)

  // 10) config_tx 并发事务锁：写配置统一串行，指纹只在原子提交成功后更新
  assert.match(cfgtx, /static TX_LOCK: Mutex<\(\)>/)
  assert.match(cfgtx, /pub fn lock_tx\(\) -> TxGuard/)
  assert.match(cfgtx, /fn tx_serialized_under_concurrency/)
  assert.match(rs, /let _tx = crate::config_tx::lock_tx\(\);/)
  assert.match(rs, /fn write_config_unlocked\(shared: &SharedState\) -> Result<PathBuf, String>/)
  const wcu = rs.slice(rs.indexOf('fn write_config_unlocked'), rs.indexOf('fn reload_config_tx'))
  assert.match(wcu, /commit_atomic\(&dir, &tmp\)[\s\S]*?config_fingerprint = fp/)
  assert.doesNotMatch(wcu, /config_fingerprint = fp;[\s\S]*?commit_atomic/)
})

test('security and state hardening: authenticated controller, HTTP status errors, managed config fields, stop/start exclusion', () => {
  const rust = read('../src-tauri/src/app.rs');
  const runstate = read('../src-tauri/src/runstate.rs');
  assert.match(rust, /static CONTROLLER_SECRET: OnceLock<Result<String, String>>/);
  assert.match(rust, /Authorization: Bearer \{\}/);
  assert.match(rust, /mihomo API 请求失败（HTTP \{\}）/);
  assert.match(rust, /const AUTHORITATIVE_CONFIG_KEYS: &\[&str\] = &\[[\s\S]*?"mixed-port"[\s\S]*?"external-controller", "secret", "tun"/); assert.match(rust, /for key in AUTHORITATIVE_CONFIG_KEYS/);
  assert.match(rust, /let known = w_ok && sec_ok && socks_ok/);
  assert.match(read('../src-tauri/src/system_command.rs'), /std::thread::Builder::new\(\)\.name\("cmd-stdout-reader"/); // P0-006：读线程创建失败可感知
  assert.match(runstate, /if self.starting \|\| self.stopping/);
});

test('commercial hardening: privileged helper hash binding, state recovery, DNS UDP, strict booleans and launch agent lifecycle', () => {
  const rust = read('../src-tauri/src/app.rs');
  const stateStore = read('../src-tauri/src/state_store.rs');
  const lib = read('../src-tauri/src/lib.rs');
  assert.match(lib, /mod state_store;/);
  assert.match(rust, /crate::state_store::save_atomic/);
  assert.match(stateStore, /corrupt_primary_does_not_overwrite_valid_backup/);
  assert.match(stateStore, /valid_primary_becomes_backup_before_replace/);
  assert.match(stateStore, /create_new\(true\)/);
  assert.match(rust, /v5 \$hash/);
  assert.match(rust, /shasum -a 256/);
  assert.match(rust, /mihomo source changed during privileged install/);
  assert.doesNotMatch(rust, /tun-helper\.tmp\.sh/);
  assert.match(rust, /kernel stop timeout/);
  assert.match(rust, /UDP.*?connect|connect\(server\)/s);
  assert.match(rust, /toggle 参数必须是布尔值/);
  assert.match(rust, /TUN 参数必须是布尔值/);
  assert.match(rust, /launchctl.*?bootstrap/s);
  assert.match(rust, /launchctl.*?bootout/s);
  assert.match(rust, /开机自启动设置失败/);
});

test('architecture extraction: durable state and system process execution have dedicated modules', () => {
  const lib = read('../src-tauri/src/lib.rs');
  const commands = read('../src-tauri/src/system_command.rs');
  const app = read('../src-tauri/src/app.rs');
  assert.match(lib, /mod state_store;/);
  assert.match(lib, /mod system_command;/);
  assert.match(app, /use crate::system_command::\{run_cmd, run_cmd_timeout\}/);
  assert.doesNotMatch(app, /fn run_cmd_timeout\(/);
  assert.match(commands, /timeout_command_captures_stdout_without_deadlock/);
  assert.match(commands, /Result<String, String>/);
  assert.match(commands, /timeout_command_distinguishes_timeout_and_nonzero_exit/);
  assert.match(commands, /child\.kill\(\)/);
  assert.match(commands, /reader\.join\(\)/);
});

test('TUN ownership: own IPv4+global IPv6 utun cannot be mistaken for a foreign tunnel', () => {
  const rust = read('../src-tauri/src/app.rs');
  assert.match(rust, /本软件自身接口/);
  assert.match(rust, /if ours \|\| !up/);
  assert.match(rust, /fn tun_ipv6_routes_on_iface/);
  assert.match(rust, /fn own_tun_iface/);
  assert.match(rust, /let v6_still = own_tun_iface/);
  assert.match(rust, /globalMerge YAML 无效/);
});

test('transactional hardening: state persistence errors propagate, IPC rollback, helper protocol and first-run log safety', () => {
  const rust = read('../src-tauri/src/app.rs');
  const dispatch = rust.slice(rust.indexOf('fn dispatch('), rust.indexOf('\nfn normalize_rule'));
  const settings = rust.slice(rust.indexOf('fn settings('), rust.indexOf('\nfn save_kernel_config'));
  assert.match(rust, /static STATE_SAVE_LOCK: Mutex<\(\)>/);
  assert.match(rust, /fn restore_state\(shared: &SharedState, previous: &Value\) -> Result<\(\), String>/);
  assert.match(rust, /fn state_file_matches\(expected: &Value\)/);
  assert.match(dispatch, /let previous_state = if is_switch_channel\(channel\)/);
  assert.match(rust, /PROXY_SWITCH_LOCK/);
  assert.match(rust, /TUN_SWITCH_LOCK/);
  assert.match(dispatch, /if result\.is_err\(\)/);
  assert.match(dispatch, /restore_state\(shared, &previous_state\)/);
  assert.match(rust, /fn commit_state_guard[\s\S]*?保存状态失败，操作未确认成功/); // P0-001：错误文案在锁外提交函数里
  assert.match(dispatch, /commit_state_guard\(shared, sh\)\?;/);
  assert.match(settings, /commit_candidate_state\(shared, &previous, st\)\?;/); // P0-001：候选状态改为锁外写盘提交
  assert.match(settings, /launch_rollback/);
  assert.match(rust, /fn parse_tun_helper_status\(out: &str\)/);
  assert.match(rust, /fn persist_controller_secret\(path: &Path, value: &str\)/);
  assert.match(rust, /controller_secret_corruption_is_quarantined_and_replaced/);
  assert.match(rust, /无法识别 TUN 特权助手版本，拒绝以不确定协议启动/);
  assert.match(rust, /root 内核副本与应用内核版本不一致/);
  assert.match(rust, /log_options\.create\(true\)\.append\(true\)/);
  assert.match(rust, /拒绝以管理员权限启动/);
  assert.doesNotMatch(rust, /tun_helper_version\(\)\.unwrap_or\(3\)/);
});

test('engineering baseline: documented IPC channels match Rust dispatch and proxy quality boundaries', () => {
  const ipc = read('../src-tauri/src/ipc.rs')
  const rust = read('../src-tauri/src/app.rs')
  const dispatch = rust.slice(rust.indexOf('fn dispatch('), rust.indexOf('\nfn normalize_rule'))
  const apiDoc = read('../docs/engineering/02_IPC_API_CONTRACT.md')
  const productDoc = read('../docs/engineering/00_PRODUCT_SCOPE.md')
  const networkDoc = read('../docs/engineering/03_NETWORK_AND_PORTS.md')
  const channelBlock = ipc.slice(ipc.indexOf('pub const CHANNELS'), ipc.indexOf('];', ipc.indexOf('pub const CHANNELS')))
  const channels = [...channelBlock.matchAll(/"([a-z0-9-]+)"/g)].map(m => m[1])
  const arms = [...dispatch.matchAll(/^\s*"([a-z0-9-]+)"\s*=>/gm)].map(m => m[1])
  assert.equal(channels.length, 56)
  assert.deepEqual([...channels].sort(), [...arms].sort(), 'CHANNELS and dispatch must stay in sync')
  for (const channel of channels) assert.ok(apiDoc.includes('`' + channel + '`'), `API contract missing ${channel}`)
  assert.match(productDoc, /不能单方面保证结果/)
  assert.match(networkDoc, /当前 `speedtest` 多源下载不是 YouTube 4K 专项测试/)
  assert.match(rust, /const MIXED_PORT: u16 = 47617/)
  assert.match(rust, /const CONTROL_PORT: u16 = 19092/)
  assert.match(rust, /const DNS_PORT: u16 = 1055/)
})

test('page failure isolation: each business page has an independent Vue boundary', () => {
  const app = read('../src/App.vue')
  const boundary = read('../src/components/PageErrorBoundary.vue')
  for (const page of ['home','proxy','sub','settings','rules','logs']) {
    assert.match(app, new RegExp(`<PageErrorBoundary v-if="page==='${page}'" page-key="${page}">`))
  }
  assert.match(boundary, /onErrorCaptured\(/)
  assert.match(boundary, /return false/)
  assert.match(boundary, /重新加载页面/)
})

test('optional node/version failures do not abort the app refresh pipeline', () => {
  const app = read('../src/App.vue')
  assert.match(app, /内核版本读取失败，保留应用界面/)
  assert.match(app, /节点数据刷新失败，保留上次节点快照/)
  assert.match(app, /let p = \{ proxies: \{\} \}/)
})

test('global fatal error notification is non-blocking, not a full-screen modal', () => {
  const main = read('../src/main.js')
  assert.match(main, /top:12px;right:12px/)
  assert.match(main, /pointer-events:none/)
  assert.doesNotMatch(main, /inset:0;z-index:2147483647;display:flex/)
})

test('security 1+2+4: secret not exposed, shared recursive config blacklist, https+SSRF subscription fetch', () => {
  const rust = read('../src-tauri/src/app.rs')
  // 安全项1：get-kernel-config 下发前删 secret 字段
  const gkc = rust.slice(rust.indexOf('"get-kernel-config"'), rust.indexOf('"save-kernel-config"'))
  assert.match(gkc, /io\.remove\("secret"\)/)
  assert.match(gkc, /strip_forbidden_config_keys/)
  // 安全项2：共用黑名单含 providers/external-ui/listeners，递归检查，保存与应用两处都堵
  assert.match(rust, /const FORBIDDEN_CONFIG_KEYS/)
  for (const k of ['proxy-providers', 'rule-providers', 'external-ui', 'external-ui-url', 'listeners', 'secret', 'external-controller', 'tun']) {
    assert.ok(rust.includes(`"${k}"`), `blacklist missing ${k}`)
  }
  assert.match(rust, /fn find_forbidden_config_key\(v: &Value, path: &str\)/)
  assert.match(rust, /find_forbidden_config_key\(val, &p\)/) // 递归进嵌套对象
  assert.match(rust, /globalMerge 不允许包含应用管理\/危险字段/)
  assert.match(rust, /内核配置不允许包含应用管理\/危险字段/)
  assert.doesNotMatch(rust, /只保留用户内核配置里自定义的 listeners/)
  // 安全项4：https 强制、SSRF 校验、手动重定向逐跳校验、错误脱敏只留域名
  assert.match(rust, /fn validate_subscription_url/)
  assert.match(rust, /订阅链接必须使用 https:\/\//)
  assert.match(rust, /fn is_public_ip/)
  assert.match(rust, /is_link_local\(\)/)
  assert.match(rust, /resolve_to_addrs\(&v\.host, &v\.pinned\)/)
  const fetchSub = rust.slice(rust.indexOf('fn fetch_subscription'), rust.indexOf('fn download_sub'))
  assert.match(fetchSub, /Policy::none\(\)/)
  assert.match(fetchSub, /validate_subscription_url\(&current\)/)
  assert.match(fetchSub, /e\.without_url\(\)/)
  assert.doesNotMatch(fetchSub, /Policy::limited/)
  assert.doesNotMatch(rust, /链接不对，要以 http:\/\/ 或 https:\/\//)
  // Rust 单元测试随源码走
  assert.match(rust, /fn forbidden_keys_found_recursively_and_normalized/)
  assert.match(rust, /fn subscription_url_rejects_http_and_internal/)
})

test('安全项5 热更新分级授权: 远程origin只许只读白名单, 敏感通道只许打包界面', () => {
  const ipc = read('../src-tauri/src/ipc.rs')
  const rs = read('../src-tauri/src/app.rs') // include 展开，含 bridge.rs/hot_update.rs
  const cap = JSON.parse(read('../src-tauri/capabilities/default.json'))
  // capabilities remote 只放行热更新本地 origin，不许放宽到外部站点/通配
  assert.deepEqual(cap.remote.urls, ['http://127.0.0.1:47638/*', 'http://127.0.0.1:47638'])
  // 白名单解析：8 个低敏只读/低风险，且都是已知通道（审计收窄）
  const wlBlock = ipc.slice(ipc.indexOf('REMOTE_ALLOWED_CHANNELS'), ipc.indexOf('];', ipc.indexOf('REMOTE_ALLOWED_CHANNELS')))
  const whitelist = [...wlBlock.matchAll(/"([a-z][a-z0-9-]*)"/g)].map(m => m[1])
  assert.equal(whitelist.length, 8)
  const chBlock = ipc.slice(ipc.indexOf('pub const CHANNELS'), ipc.indexOf('];', ipc.indexOf('pub const CHANNELS')))
  const channels = [...chBlock.matchAll(/"([a-z][a-z0-9-]*)"/g)].map(m => m[1])
  assert.equal(channels.length, 56)
  for (const ch of whitelist) assert.ok(channels.includes(ch), `白名单 ${ch} 不是已知通道`)
  // 敏感通道绝不进白名单：剪贴板/订阅原文/TUN/设置写入/内核控制等
  for (const ch of ['copy-text','read-clipboard','get-sub-url','get-sub-profile','tun','settings',
    'toggle','toggle-force','mode','select-node','select-proxy','geo-update','save-kernel-config',
    'import-sub','delete-sub','refresh-sub','add-rule','delete-rule','delay','speedtest','close-connection',
    'connections','diagnostics','helper-integrity','logs','read-traffic-log','rules-info','proxy-info','network-info','wifi-info','proxy-leftovers']) {
    assert.ok(!whitelist.includes(ch), `敏感通道 ${ch} 不许进热更新白名单`)
  }
  // bridge 入口必须先按窗口 origin 授权、再 dispatch（顺序不能反）
  const bridgeFn = rs.slice(rs.indexOf('async fn bridge('))
  assert.match(bridgeFn, /window: tauri::WebviewWindow/)
  assert.match(bridgeFn, /caller_tier\(u\.scheme\(\), u\.host_str\(\), u\.port\(\)\)/)
  assert.match(bridgeFn, /CallerTier::Unknown/) // URL 读不到 fail-closed
  assert.ok(bridgeFn.indexOf('authorize_channel(tier, &channel)') < bridgeFn.indexOf('dispatch(&shared'),
    'authorize_channel 必须在 dispatch 之前')
  // origin 判定：打包 tauri://、热更新 47638、其余 Unknown
  assert.match(ipc, /scheme == "tauri" \|\| host == "tauri\.localhost"/)
  assert.match(ipc, /port == Some\(47638\)/)
  assert.match(ipc, /FORBIDDEN:/)
})

test('identity isolated as ClashMimoV1, data dir VueClashMimoV1', () => {
  const pkg = JSON.parse(read('../package.json'))
  const conf = JSON.parse(read('../src-tauri/tauri.conf.json'))
  const rs = read('../src-tauri/src/app_parts/base.rs')
  assert.equal(pkg.version, '1.0.3')
  assert.equal(pkg.name, 'clash-mimo-v1')
  assert.equal(conf.productName, 'ClashMimoV1')
  assert.equal(conf.app.windows[0].title, 'ClashMimoV1')
  assert.match(read('../src-tauri/Cargo.toml'), /^name = "clash-mimo-v1"$/m)
  assert.match(read('../index.html'), /<title>ClashMimoV1<\/title>/)
  assert.equal(conf.version, '1.0.3')
  assert.equal(conf.identifier, 'com.guoyuan.vueclashmimo.gptv1')
  assert.match(rs, /join\("VueClashMimoV1"\)/)
  assert.match(rs, /const MIXED_PORT: u16 = 47617/)
  assert.match(rs, /const HOT_PORT: u16 = 47638/)
  assert.doesNotMatch(read('../src-tauri/src/app_parts/state_persist.rs'), /seed_subscriptions_from_v1/)
})

test('csp enabled whitelist, no globalScript UI entry, LICENSE exists',()=>{const c=JSON.parse(read('../src-tauri/tauri.conf.json'));assert.ok(c.app.security.csp);assert.match(c.app.security.csp,/47638/);assert.match(c.app.security.csp,/api\.github\.com/);assert.match(c.app.security.csp,/object-src 'none'/);const vue=read('../src/App.vue');assert.doesNotMatch(vue,/openEditor\('script'\)/);assert.match(read('../LICENSE'),/MIT License/)});

test('shared domain locks split: app_parts complete, four locks, no single-lock residue', () => {
  const appRaw = fs.readFileSync(new URL('../src-tauri/src/app.rs', import.meta.url), 'utf8')
  const includes = [...appRaw.matchAll(/^include!\("app_parts\/([^"]+)"\);$/gm)].map(m => m[1])
  assert.deepEqual(includes, ['base.rs','state_persist.rs','tx.rs','traffic.rs','log_and_threads.rs','config_and_core.rs','proxy_system.rs','node_switch.rs','core_tun.rs','probe_network.rs','ipc_dispatch.rs','diagnostics.rs','hot_update.rs','bridge.rs','lifecycle.rs'],
    'app.rs 业务模块 include 顺序/清单变化须同步本断言与 README/BUG_LOG')
  const onDisk = fs.readdirSync(new URL('../src-tauri/src/app_parts/', import.meta.url)).filter(f => f.endsWith('.rs')).sort()
  assert.deepEqual(onDisk, [...includes].sort(), 'app_parts/*.rs 必须全部被 app.rs include，无孤儿/漏拆文件')
  const rs = read('../src-tauri/src/app.rs')
  // 四把领域锁字段齐全，SharedState 不再是单锁
  for (const [field, dom] of [['data','DataDomain'],['runtime','RuntimeDomain'],['stats','StatsDomain'],['ui','UiDomain']])
    assert.match(rs, new RegExp(field + ': Mutex<' + dom + '>'), 'Shared 缺 ' + field + ' 领域锁')
  assert.match(rs, /pub type SharedState = Arc<Shared>;/)
  assert.doesNotMatch(rs, /Arc<Mutex<Shared>>/, '单锁 Arc<Mutex<Shared>> 残留')
  // 领域字段数：data3/runtime13/stats10/ui13，增删字段须同步归域
  const fieldCount = dom => rs.match(new RegExp('pub struct ' + dom + ' \\{([\\s\\S]*?)\\n\\}'))[1]
    .split('\n').filter(l => /^    \w+:/.test(l)).length
  assert.deepEqual(['DataDomain','RuntimeDomain','StatsDomain','UiDomain'].map(fieldCount), [3, 13, 11, 13])
  // 全锁锁序固定 data->runtime->stats->ui（lock fail-closed 与 lock_recover 两处一致，防死锁）
  for (const fn of ['fn lock(&self)', 'fn lock_recover(&self)']) {
    const body = rs.slice(rs.indexOf(fn), rs.indexOf(fn) + 600)
    const order = ['self.data', 'self.runtime', 'self.stats', 'self.ui'].map(s => body.indexOf(s))
    assert.ok(order.every((v, i) => v >= 0 && (i === 0 || v > order[i - 1])), fn + ' 锁序不是 data->runtime->stats->ui')
  }
  // 四把单域锁都有定义且都有真实调用（lock_data 曾零调用=死代码警告+data 域未真正拆出）
  for (const d of ['data', 'runtime', 'stats', 'ui']) {
    assert.match(rs, new RegExp('fn lock_' + d + '\\(&self\\)'), '缺 lock_' + d + ' 定义')
    assert.ok((rs.match(new RegExp('\\.lock_' + d + '\\(\\)', 'g')) || []).length >= 1, 'lock_' + d + ' 零调用')
  }
  assert.match(rs, /fn state_port\(shared: &SharedState\) -> u64 \{\s*\/\/[^\n]*\n\s*shared\.lock_data\(\)\.state\.get\("port"\)/,
    'state_port 是纯 data 读，必须只锁 data 域')
  // 无旧单锁裸字段访问：runtime/stats/ui 字段必须经 sh.<域>. 访问（data 域经 Deref 裸访问 state 等除外）
  const bare = /\bsh\.(core|core_pid|core_started_at|run|quitting|proxy_lease|terminal_previous|proxy_busy|tun_learn_deadline|config_fingerprint|core_log_offset|restart_fails|restart_next_at|last_totals|speed|last_proxy_speed|traffic|traffic_dirty|traffic_saved_at|traffic_prev|node_switch_at|node_switching|logs|poll_fail_logged|last_callback_alert_at|log_write_count|app|net_cache|proxy_cache|last_error_log_key|last_error_log_at|log_seq|log_pending|log_last_emit_ms|pending_focus)\b/
  assert.doesNotMatch(rs, bare, '旧单锁裸字段 sh.<字段> 残留，须改 sh.runtime/stats/ui.<字段>')
  // shared.lock() 全锁只许留在 fail-closed/跨域快照三处文件，其余模块不得新增单锁式全锁调用
  for (const f of includes) {
    if (['base.rs', 'bridge.rs', 'ipc_dispatch.rs', 'state_persist.rs'].includes(f)) continue
    assert.doesNotMatch(read('../src-tauri/src/app_parts/' + f), /\bshared\.lock\(\)/,
      f + ' 新增 shared.lock() 全锁：单域用 lock_data/runtime/stats/ui，跨域用 lock_bg')
  }
});
test('TUN settings ClashVerge params defaults + options + config generation',()=>{
  const rs=read('../src-tauri/src/app.rs'); const vue=vueAll();
  // 默认值：Mixed/Hijack/utun/全局路由开/严格关/自动出口开/any:53/MTU1500
  assert.match(rs,/"tunSettings":\{"stack":"mixed","dnsMode":"hijack","device":"utun","autoRoute":true,"strictRoute":false,"autoDetectInterface":true,"dnsHijack":"any:53","mtu":1500\}/);
  // 配置生成读 tunSettings，白名单回落
  assert.match(rs,/s @ \("system" \| "gvisor" \| "mixed" \| "mips"\)/);
  assert.match(rs,/s @ \("auto" \| "disabled" \| "native" \| "hijack"\)/);
  assert.match(rs,/"stack":tun_stack,"device":tun_device,"mtu":tun_mtu/);
  assert.match(rs,/"auto-route":tun_auto_route,"auto-detect-interface":tun_auto_detect,"dns-hijack":tun_dns_hijack,"strict-route":tun_strict_route/);
  // 保存校验
  assert.match(rs,/TUN 堆栈只能是 System \/ gVisor \/ Mixed \/ MIPS/);
  assert.match(rs,/MTU 只能填 576–9000/);
  // 界面选项
  for (const o of ['>System<','>gVisor<','>Mixed<','>MIPS<','>Auto<','>Disabled<','>Native<','>Hijack<','虚拟网卡名称','自动设置全局路由','严格路由','自动选择流量出口接口','DNS 劫持','最大传输单元 MTU','保存 TUN 设置']) assert.ok(vue.includes(o), o);
});


// P1/P2 骨架（2026-12-27）：RunState 裁决 / 权威字段 / effects / 订阅自动更新+用量 / 连接页 / 日志推送 / format 拆分
import { fmtGB, fmtBytes, pct as pctFn } from '../src/format.js'
import { validateStateSnapshot } from '../src/state-contract.js'
test('P1 RunState verdict is single source', () => {
  const rs = read('../src-tauri/src/runstate.rs')
  assert.match(rs, /pub fn verdict\(/)
  assert.match(rs, /effectiveProxy/)
  assert.match(rs, /verdict_observed_wins_no_fake_connected/)
  const app = read('../src-tauri/src/app.rs')
  assert.match(app, /snapshot_with\(running, system_on\)/)
  assert.match(app, /裁决出口：running\/systemProxyOn\/tun 只认 RunState verdict/)
  const vue = read('../src/App.vue')
  assert.match(vue, /s\.runState\?\.effectiveProxy/)
  assert.match(vue, /s\.runState\?\.tun/)
  const ok = { running: true, coreRunning: true, tun: false, subscriptions: [], mode: 'rule', port: 47617,
    runState: { proxyState: 'active', tun: false, effectiveProxy: true, effectiveTun: false } }
  assert.equal(validateStateSnapshot(ok), ok)
  assert.throws(() => validateStateSnapshot({ ...ok, runState: undefined }), /runState/)
  assert.throws(() => validateStateSnapshot({ ...ok, runState: { proxyState: 'active', tun: false } }), /runState/)
})
test('P1 authoritative config fields restored after merge', () => {
  const app = read('../src-tauri/src/app.rs')
  assert.match(app, /AUTHORITATIVE_CONFIG_KEYS/)
  for (const k of ['mixed-port','allow-lan','mode','log-level','ipv6','external-controller','secret','tun','dns','proxies','proxy-groups','rules'])
    assert.ok(app.includes(`"${k}"`), k)
  assert.match(app, /restore_authoritative_config\(o, &authoritative\)/)
  assert.match(app, /authoritative_fields_restored_after_user_merge/)
})
test('P1 setting effects mapping', () => {
  const app = read('../src-tauri/src/app.rs')
  assert.match(app, /fn setting_effects\(/)
  assert.match(app, /\("port", &\["reload-core", "reapply-system-proxy"\]\)/)
  assert.match(app, /\("subAutoUpdateHours", &\["reschedule-sub-auto"\]\)/)
  assert.match(app, /let need_reload_config = effects\.contains\(&"reload-config"\)/)
  assert.match(app, /setting_effects_table/)
})
test('P1 subscription auto-update + usage display', () => {
  const app = read('../src-tauri/src/app.rs')
  assert.match(app, /fn sub_auto_update_loop\(/)
  assert.match(app, /spawn_supervised\(&shared_setup, "sub-auto-update-loop", sub_auto_update_loop\)/)
  assert.match(app, /dispatch\(&shared, "refresh-sub"/) // 复用手动刷新通道，不另开后门
  assert.match(app, /fn parse_subscription_userinfo\(/)
  assert.match(app, /"remaining"/)
  assert.match(app, /nextAutoUpdateAt/)
  assert.match(app, /"subAutoUpdateHours":24/)
  const vue = vueAll()
  assert.match(vue, /下次自动更新/)
  assert.match(vue, /订阅自动更新/)
  assert.match(vue, /剩余：/)
  assert.equal(fmtGB(1024 ** 3), '1GB')
  assert.equal(fmtBytes(1536), '1.5 KB')
  assert.equal(pctFn({ used: 50, total: 200 }), 25)
})
test('P2 connections page + log push + format split', () => {
  const app = read('../src-tauri/src/app.rs')
  assert.match(app, /"connections" =>/)
  assert.match(app, /"close-connection" =>/)
  assert.match(app, /fn sanitize_connections\(/)
  assert.match(app, /app\.emit\("log-batch"/)
  assert.match(app, /log_seq/)
  const vue = vueAll()
  assert.match(vue, /ConnectionsPage/)
  assert.match(vue, /id:'connections',name:'连接'/)
  assert.match(vue, /log-batch/)
  assert.match(read('../src/App.vue'), /from '\.\/format\.js'/)
  assert.doesNotMatch(read('../src/App.vue'), /const fmtGB =/)
})

// 2026-12-27 终端注入清理 + 退出还原接管前网络配置（用户强调两条）
test('terminal env cleanup and exit restore previous network config', () => {
  const rs = read('../src-tauri/src/app.rs')
  // 注入剥离：多组/残缺块/孤儿 END/只剩签名行都清，用户单变量行与接管前行保留（Rust 单测锁行为）
  assert.match(rs, /fn strip_terminal_env_block_except/)
  assert.match(rs, /fn is_terminal_env_signature_line/)
  assert.match(rs, /terminal_env_strip_and_previous_restore_rules/)
  const termEnv = rs.slice(rs.indexOf('fn set_terminal_env'), rs.indexOf('fn clear_terminal_env_unless_proxy_active')); assert.doesNotMatch(termEnv, /read_to_string\(&f\)\.unwrap_or_default\(\)/, '读 rc 失败不得按空文件覆盖'); assert.match(termEnv, /Err\(_\) => \{ errors\.push/)
  // 1) 退出还原：cleanup 先同步清终端、TUN 置关落盘，再并行还原系统代理/停内核
  const cleanup = rs.slice(rs.indexOf('fn cleanup(shared:'))
  assert.ok(cleanup.indexOf('set_terminal_env(shared, false)') < cleanup.indexOf('spawn_named("cleanup-proxy"'), '退出先同步清终端注入')
  assert.match(cleanup, /o\.insert\("tun"\.into\(\), json!\(false\)\)/)
  assert.match(cleanup, /persist_after_unlock\(shared, sh, "exit restore tun off"\)/)
  assert.match(cleanup, /stop_system_proxy_only\(&shared2\)/)
  assert.match(cleanup, /stop_core\(&shared3\)/)
  // 接管前快照捕获与还原：租约存 previous/bypass，只还原仍指向本软件的项，死端口不还原
  assert.match(rs, /previous: Value/)
  assert.match(rs, /previous_bypass: Vec<String>/)
  assert.match(rs, /fn restore_lease_entries/)
  assert.match(rs, /fn previous_proxy_restorable/)
  assert.match(rs, /lease\.previous = previous\.clone\(\)/)
  assert.match(rs, /已关闭并还原接管前设置/)
  // 2) 系统代理关闭就关闭终端注入（stop_system_proxy_only 无条件清 + 还原接管前终端行）
  const stopProxy = rs.slice(rs.indexOf('fn stop_system_proxy_only'), rs.indexOf('fn require_subscription'))
  assert.match(stopProxy, /let env_note = set_terminal_env\(shared, false\)/)
  assert.match(stopProxy, /清理终端代理注入并还原接管前终端设置/)
  assert.match(rs, /terminal_previous: Vec<\(String, String\)>/)
  // 关 TUN 清注入（系统代理仍开保留）、启动残留核对
  const tunBranch = rs.slice(rs.indexOf('"tun" => {'), rs.indexOf('"mode" => {'))
  assert.match(tunBranch, /clear_terminal_env_unless_proxy_active\(shared, "关 TUN 清理终端注入"\)/)
  assert.match(rs, /if ours \{ set_terminal_env\(&s3, true\) \} else \{ set_terminal_env\(&s3, false\) \}/)
})

test('TUN助手v5专项审计: sudoers最小权限/只认本app配置/防穿越/防注入', () => {
  const rs = read('../src-tauri/src/app.rs')
  // sudoers: 精确三子命令 + Defaults env_reset/!setenv/secure_path；用户名只认 id -un，拒绝 ALL/root
  assert.match(rs, /Defaults!\{h\} env_reset, !setenv, secure_path=/)
  // 安装失败原因不能丢: osascript 报错在 stderr, 交互命令必须带退出码+stderr, 取消(-128)与脚本失败分开报
  const sc = read('../src-tauri/src/system_command.rs')
  assert.match(sc, /o\.stderr/)
  assert.match(rs, /\(-128\)/)
  assert.match(rs, /管理员授权被取消/)
  assert.doesNotMatch(rs, /secure_path=\\\\"/)
  assert.match(rs, /NOPASSWD: \{h\} start, \{h\} stop, \{h\} status/)
  assert.match(rs, /run_cmd\("\/usr\/bin\/id", &\["-un"\]\)/)
  assert.match(rs, /user == "root" \|\| user == "ALL"/)
  // 助手脚本: 固定 PATH/umask、参数个数恰为1、绝对路径命令、无裸 cat/rm
  assert.match(rs, /PATH=\/usr\/bin:\/bin:\/usr\/sbin:\/sbin/)
  assert.match(rs, /\[ \$# -eq 1 \]/)
  assert.doesNotMatch(rs, /pid=\$\(cat /)
  assert.doesNotMatch(rs, /^\s*rm -f "\$PIDFILE"/m)
  // 只认本app配置: 精确命令行锚定，子串匹配删除
  assert.match(rs, /"\$KERNEL -d \$dir"/)
  assert.doesNotMatch(rs, /\*VueClashMimoV1\/mihomo\*/)
  // 路径穿越: 逐级父目录属主/符号链接/组其他可写 + config.yaml 校验 + home 拒绝 ..
  assert.match(rs, /"\$home\/Library\/Application Support" "\$base" "\$dir" "\$logs"/)
  assert.match(rs, /\*\/\.\.\/*/ )
  assert.match(rs, /config\.yaml/)
  assert.match(rs, /bad config file/)
  // 旧助手不以 root 常驻、只认 v5 协议
  assert.match(rs, /if \*v < 5/)
  assert.match(rs, /if hv != 5/)
  assert.match(rs, /helper v5/)
  assert.match(rs, /v5 \$hash/)
})
test('前端拆分: 六页组件+EditorModal+styles/app.css，App.vue只作状态中枢', () => {
  for (const f of ['HomePage','NodesPage','SubscriptionsPage','RulesPage','LogsPage','SettingsPage','EditorModal'])
    assert.ok(fs.existsSync(new URL('../src/components/'+f+'.vue', import.meta.url)), f)
  assert.ok(fs.existsSync(new URL('../src/styles/app.css', import.meta.url)), 'styles/app.css')
  const app = read('../src/App.vue')
  assert.match(app, /<style src="\.\/styles\/app\.css"><\/style>/)
  assert.doesNotMatch(app, /<style>\n/)
  assert.match(app, /import EditorModal from '\.\/components\/EditorModal\.vue'/)
  assert.ok(app.length < 90000, 'App.vue 已瘦身: ' + app.length)
})
test('arm64说明: README写明仅Apple Silicon与构建/验证命令', () => {
  const readme = read('../README.md')
  assert.match(readme, /仅支持 Apple Silicon（arm64）/)
  assert.match(readme, /mihomo-darwin-arm64/)
  assert.match(readme, /aarch64-apple-darwin/)
  assert.match(readme, /Intel/)
})


test('审计修复: tunnels/合并键堵死, geo固定校验, 助手v5自检, state脱敏', () => {
  const rust = read('../src-tauri/src/app.rs')
  const ipc = read('../src-tauri/src/ipc.rs')
  assert.match(rust, /"tunnels", "<<"/)
  assert.match(rust, /fn strip_forbidden_config_value/)
  assert.match(rust, /"geo-auto-update":false/)
  assert.match(rust, /const PINNED_GEO/)
  assert.match(rust, /fn ensure_pinned_geo_files/)
  assert.doesNotMatch(rust, /core_api\("POST", "\/configs\/geo"/)
  assert.match(rust, /version != Some\(5\)/)
  assert.match(rust, /TUN 特权助手 v5 正常/)
  assert.match(rust, /"globalMerge" \| "globalScript" \| "kernelConfigOverride"/)
  assert.match(ipc, /port == Some\(5174\)/)
  const gi = read('../.gitignore')
  assert.match(gi, /\*\.bak-\*/)
  assert.match(gi, /\.backup-\*\//)
})

test('点X隐藏后台不退出, Dock退出/Cmd+Q完全退出停内核', () => {
  const rs = read('../src-tauri/src/app.rs')
  // Dock退出/Cmd+Q: ExitRequested 直写日志 + cleanup 后 process::exit
  assert.match(rs, /RunEvent::ExitRequested \{ \.\. \} => \{[\s\S]*?append_core_log_direct\("收到 ExitRequested[\s\S]*?cleanup\(&shared_run\);\s*\n\s*std::process::exit\(0\);/)
  // macOS Dock/Cmd+Q 主路径是 RunEvent::Exit (NSApp terminate 直达 WillTerminate):
  // 同步 cleanup 后直接结束进程, 一次完全退出
  assert.match(rs, /RunEvent::Exit => \{[\s\S]*?append_core_log_direct\("收到 RunEvent::Exit（Dock 退出\/Cmd\+Q）[\s\S]*?cleanup\(&shared_run\);\s*\n\s*std::process::exit\(0\);/)
  // 点 X = CloseRequested: prevent_close + hide 隐藏后台, 不 cleanup 不退出;
  // 已在退出清理中 (quitting) 才放行关窗
  assert.match(rs, /WindowEvent::CloseRequested \{ api, \.\. \} = event \{[\s\S]*?let quitting = shared_event\.lock_runtime\(\)\.quitting;[\s\S]*?api\.prevent_close\(\);\s*\n\s*let _ = window\.hide\(\);[\s\S]*?append_core_log_direct\("点 X 隐藏到后台（不退出，内核常驻）"\)/)
  assert.doesNotMatch(rs, /prevent_exit\(\)/)
  // cleanup 入口先直写日志再取锁, Dock 退出卡锁也能定位
  assert.match(rs, /fn cleanup\(shared: &SharedState\) \{\s*\n\s*\/\/ 入口先直写日志再取锁[\s\S]*?append_core_log_direct\("退出清理入口"\);\s*\n\s*if shared\.lock_runtime\(\)\.quitting/)
  // 退出清理直写日志不取锁, 卡锁也能定位
  assert.match(rs, /append_core_log_direct\("退出清理开始/)
  // stop_core 句柄为空也要停: 助手 stop + 按 pid 核对命令行 kill + 等端口释放
  assert.match(rs, /子进程句柄为空不等于内核不在[\s\S]*?run_tun_helper\(&\["stop"\]\)[\s\S]*?is_own_core_cmdline\(&cmd\)[\s\S]*?wait_ports_free\(shared, 5\)/)
})

test('开关独立准确: 各自busy/锁/最后点击排队, TUN先装助手再写意愿', () => {
  const vue = read('../src/App.vue')
  const rs = read('../src-tauri/src/app.rs')
  assert.match(vue, /proxyBusy = ref\(false\), tunBusy = ref\(false\)/)
  assert.match(vue, /proxyDesired = target/)
  assert.match(vue, /tunDesired = target/)
  assert.match(rs, /static PROXY_SWITCH_LOCK/)
  assert.match(rs, /static TUN_SWITCH_LOCK/)
  assert.match(rs, /proxy_busy: u32/)
  const tunBranch = rs.slice(rs.indexOf('"tun" =>'), rs.indexOf('"mode" =>'))
  assert.ok(tunBranch.indexOf('ensure_tun_helper') < tunBranch.indexOf('o.insert("tun"'), 'TUN 必须先装助手再写意愿')
})

test('打开不显示黄色读取提示: 状态横幅只在error时出现', () => {
  const vue = read('../src/App.vue')
  assert.match(vue, /v-if="stateHealth === 'error'" class="state-health-banner"/)
  assert.doesNotMatch(vue, /正在读取应用状态/)
})
