import test from 'node:test'
import assert from 'node:assert/strict'
import { validateStateSnapshot } from '../src/state-contract.js'
import { invokeWithTimeout } from '../src/ipc-client.js'

test('state contract rejects default-like or malformed payloads instead of treating them as observed state', () => {
  assert.throws(() => validateStateSnapshot(null), /不是对象/)
  assert.throws(() => validateStateSnapshot({ running: false }), /coreRunning/)
  assert.throws(() => validateStateSnapshot({ running: false, coreRunning: false, tun: false, subscriptions: [], mode: 'rule', port: 0, runState: { proxyState: 'off', tun: false, effectiveProxy: false, effectiveTun: false } }), /port/)
  const valid = { running: false, coreRunning: false, tun: false, subscriptions: [], mode: 'rule', port: 47617, runState: { proxyState: 'off', tun: false, effectiveProxy: false, effectiveTun: false } }
  assert.equal(validateStateSnapshot(valid), valid)
})

test('one IPC timeout does not block or contaminate a later independent IPC call', async () => {
  await assert.rejects(invokeWithTimeout(() => new Promise(() => {}), 'stalled', null, 5), /stalled.*未响应/)
  assert.deepEqual(await invokeWithTimeout(async (channel) => ({ channel, ok: true }), 'healthy', null, 100), { channel: 'healthy', ok: true })
})

test('write-operation IPC timeout is reported as unknown result with reconciliation hint', async () => {
  const { isWriteChannel } = await import('../src/ipc-client.js')
  for (const ch of ['toggle', 'toggle-force', 'tun', 'settings', 'import-sub', 'refresh-sub', 'delete-sub', 'switch-sub', 'save-kernel-config', 'select-node']) {
    assert.equal(isWriteChannel(ch), true, `${ch} 应为写命令`)
  }
  for (const ch of ['state', 'logs', 'proxies', 'delay', 'speedtest', 'proxy-info', 'version']) {
    assert.equal(isWriteChannel(ch), false, `${ch} 应为只读命令`)
  }
  await assert.rejects(
    invokeWithTimeout(() => new Promise(() => {}), 'settings', null, 5),
    /IPC settings 超过 1 秒未响应；写操作结果未知.*刷新状态核对.*不要立即重复提交/
  )
  await assert.rejects(
    invokeWithTimeout(() => new Promise(() => {}), 'logs', null, 5),
    /IPC logs 超过 1 秒未响应（只读查询超时，可稍后重试）/
  )
})

test('a late rejection after timeout remains handled and does not poison later calls', async () => {
  let rejectLate
  const stalled = invokeWithTimeout(() => new Promise((_, reject) => { rejectLate = reject }), 'late', null, 5)
  await assert.rejects(stalled, /late.*未响应/)
  rejectLate(new Error('late backend failure'))
  await new Promise(resolve => setImmediate(resolve))
  assert.equal(await invokeWithTimeout(async () => 'ok', 'next', null, 100), 'ok')
})

test('timed-out write retry reuses the same requestId for backend reconciliation; normal writes get fresh ids', async () => {
  const seen = []
  const timeoutSpy = (channel, arg, requestId) => { seen.push(requestId); return new Promise(() => {}) }
  await assert.rejects(invokeWithTimeout(timeoutSpy, 'settings', { port: 47617 }, 5), /结果未知/)
  const okSpy = async (channel, arg, requestId) => { seen.push(requestId); return 'saved' }
  assert.equal(await invokeWithTimeout(okSpy, 'settings', { port: 47617 }, 100), 'saved')
  assert.equal(seen.length, 2)
  assert.equal(typeof seen[0], 'string')
  assert.match(seen[0], /^req-[A-Za-z0-9_.:-]+$/)
  assert.equal(seen[0], seen[1], '超时后重试同一写操作必须复用 requestId，后端才能重放结果而不是重复执行')
  await invokeWithTimeout(okSpy, 'settings', { port: 47617 }, 100)
  assert.notEqual(seen[2], seen[1], '成功后的再次提交是新请求')
  const readSeen = []
  await invokeWithTimeout(async (channel, arg, id) => { readSeen.push(id) }, 'state', null, 100)
  assert.equal(readSeen[0], null, '只读通道不携带 requestId')
})

// Use Vue's real renderer + compiler-sfc when installed by npm ci. No browser or mocked error-boundary logic:
// this compiles and mounts the actual SFC, injects a descendant render exception, then exercises navigation.
let vueRuntime, sfcCompiler
try {
  vueRuntime = await import('vue')
  sfcCompiler = await import('@vue/compiler-sfc')
} catch { /* npm dependencies are absent in some offline review environments */ }

test('real PageErrorBoundary contains a child render exception while sibling navigation remains interactive', {
  skip: !vueRuntime || !sfcCompiler ? 'Vue/compiler-sfc dependencies not installed; run npm ci' : false
}, async () => {
  const fs = await import('node:fs/promises')
  const path = await import('node:path')
  const { pathToFileURL, fileURLToPath } = await import('node:url')
  const source = await fs.readFile(new URL('../src/components/PageErrorBoundary.vue', import.meta.url), 'utf8')
  const { descriptor, errors } = sfcCompiler.parse(source, { filename: 'PageErrorBoundary.vue' })
  assert.equal(errors.length, 0)
  const compiled = sfcCompiler.compileScript(descriptor, { id: 'page-error-boundary-runtime-test', inlineTemplate: true })
  const generated = path.join(path.dirname(fileURLToPath(import.meta.url)), `.page-error-boundary-${process.pid}.generated.mjs`)
  await fs.writeFile(generated, compiled.content)
  try {
    const { default: Boundary } = await import(pathToFileURL(generated).href)
    const { createRenderer, defineComponent, h, nextTick } = vueRuntime
    const host = {
      createElement: type => ({ type, props: {}, children: [], text: '' }),
      createText: text => ({ type: '#text', text, children: [] }),
      createComment: text => ({ type: '#comment', text, children: [] }),
      setText: (node, text) => { node.text = text },
      setElementText: (node, text) => { node.text = text; node.children = [] },
      patchProp: (node, key, _old, value) => { node.props[key] = value },
      insert: (node, parent, anchor = null) => {
        if (node.parent) { const old = node.parent.children.indexOf(node); if (old >= 0) node.parent.children.splice(old, 1) }
        node.parent = parent
        const index = anchor ? parent.children.indexOf(anchor) : -1
        if (index < 0) parent.children.push(node); else parent.children.splice(index, 0, node)
      },
      remove: node => { if (node.parent) { const i = node.parent.children.indexOf(node); if (i >= 0) node.parent.children.splice(i, 1) } },
      parentNode: node => node.parent || null,
      nextSibling: node => { const p = node.parent; if (!p) return null; return p.children[p.children.indexOf(node) + 1] || null },
      insertStaticContent: (content, parent, anchor = null) => { const node = { type: '#static', text: content, children: [], parent }; const index = anchor ? parent.children.indexOf(anchor) : -1; if (index < 0) parent.children.push(node); else parent.children.splice(index, 0, node); return [node, node] }
    }
    const renderer = createRenderer(host)
    let navClicks = 0
    const Broken = defineComponent({ render() { throw new Error('injected child render fault') } })
    const Root = defineComponent({ render() {
      return h('root', [
        h(Boundary, { pageKey: 'nodes' }, { default: () => h(Broken) }),
        h('button', { onClick: () => { navClicks++ } }, '导航仍可用')
      ])
    } })
    const root = host.createElement('container')
    renderer.createApp(Root).mount(root)
    await nextTick()
    const flatten = node => [node.text || '', ...(node.children || []).flatMap(flatten)].join(' ')
    assert.match(flatten(root), /这个页面暂时无法显示/)
    assert.match(flatten(root), /导航仍可用/)
    const button = root.children[0].children.find(n => n.type === 'button')
    assert.ok(button)
    button.props.onClick()
    assert.equal(navClicks, 1)
    assert.match(flatten(root), /这个页面暂时无法显示/)
  } finally {
    await fs.rm(generated, { force: true })
  }
})

test('startup and state failure are represented explicitly instead of defaulting to disconnected', async () => {
  const fs = await import('node:fs/promises')
  const app = await fs.readFile(new URL('../src/App.vue', import.meta.url), 'utf8')
  const main = await fs.readFile(new URL('../src/main.js', import.meta.url), 'utf8')
  const html = await fs.readFile(new URL('../index.html', import.meta.url), 'utf8')
  const home = await fs.readFile(new URL('../src/components/HomePage.vue', import.meta.url), 'utf8')
  const settings = await fs.readFile(new URL('../src/components/SettingsPage.vue', import.meta.url), 'utf8')
  assert.match(main, /import\('\.\/App\.vue'\)/)
  assert.match(html, /startup-fallback/)
  // 启动页默认隐藏不闪现，失败/超时才显示（2026-12-27 用户反馈闪1秒）
  assert.match(html, /id="startup-fallback" hidden/)
  assert.match(main, /fallback\.hidden = false/)
  assert.match(app, /stateHealth = ref\('loading'\)/)
  assert.match(app, /stateHealth\.value = 'error'/)
  assert.match(app, /状态尚未确认/)
  assert.match(home, /stateHealth !== 'ready' \? '状态未知'/)
  assert.match(home, /:disabled="stateHealth !== 'ready'" @click="toggle"/)
  assert.match(home, /pending:proxyBusy/)
  assert.match(home, /pending:tunBusy/)
  assert.match(settings, /stateHealth !== 'ready' \? '状态未知'/)
  assert.match(settings, /pending:proxyBusy/)
  assert.match(settings, /pending:tunBusy/)
})

test('Rust state IPC fails closed on poisoned shared state instead of panicking at its second lock', async () => {
  const fs = await import('node:fs/promises')
  // app.rs 已拆为 app_parts/*.rs，按 include 顺序展开回同一模块原文再断言
  let backend = await fs.readFile(new URL('../src-tauri/src/app.rs', import.meta.url), 'utf8')
  for (const m of [...backend.matchAll(/^include!\("([^"]+)"\);$/gm)]) {
    const part = (await fs.readFile(new URL('../src-tauri/src/' + m[1], import.meta.url), 'utf8')).replace(/\n$/, '')
    backend = backend.replace(m[0], () => part)
  }
  const stateBranch = backend.slice(backend.indexOf('"state" => {'), backend.indexOf('"proxies" => {', backend.indexOf('"state" => {')))
  assert.match(stateBranch, /shared\.lock\(\)\.map_err\(\|_\| "状态锁已中毒，拒绝读取不可信运行状态"/)
})
