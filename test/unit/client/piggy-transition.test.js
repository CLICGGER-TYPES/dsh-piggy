// @ts-check
import assert from 'node:assert/strict'
import { test } from 'node:test'

import { MIGRATION_NOTICE_KEY, PIGGY_QUARK_URL, PIGGY_RELEASES_URL, PIGGY_URL, linkPrompt } from '../../../src/client/piggy-transition.js'
import { MAX_COPY_CJK, cjkCount } from '../../helpers/copy-budget.js'
import { SNAPSHOT, contentOf, findByAttr, hostOf, mount, openPanel, settle } from '../../helpers/bundle.js'

const json = data => ({ ok: true, status: 200, async json() { return data } })
const entry = dom => findByAttr(contentOf(dom), 'data-piggy-transition', 'true')
const link = dom => findByAttr(entry(dom), 'data-piggy-link', 'true')
const migration = dom => findByAttr(hostOf(dom), 'data-external-dialog', 'migration')
const dismissMigration = dom => findByAttr(migration(dom), 'data-external-action', 'dismiss')?.fire('click')

function checkCopy(card) {
  card.walk(node => assert.ok(cjkCount(node.textContent) <= MAX_COPY_CJK, node.textContent))
  assert.match(card.allText(), /Rust 版 piggy/)
  assert.match(card.allText(), /界面已冻结/)
  assert.match(card.allText(), /我的家园.*联机聊天.*动森语/)
}

test('DSH 设置一次点击即连接，展示真实状态、可用下载链接与切回入口', async () => {
  let linked = false
  const { dom, calls } = await mount({
    fetch: async (url, init) => {
      if (url.endsWith('/external/connect')) {
        assert.deepEqual(JSON.parse(init.body), { mode: 'piggy' })
        linked = true
      }
      if (url.includes('/external/')) return json(linked ? {
        ok: true, mode: 'external', workOnly: true, pigState: 'paused', connection: 'connected',
        source: { summary: { name: '内嵌猪' } }, target: { workOnly: true },
      } : { ok: true, mode: 'embedded' })
      if (url.endsWith('/state') && linked) return json({ ok: true, pig: null, link: { state: 'connected', workOnly: true } })
      return null
    },
  })
  openPanel(dom, 'settings')
  await settle()
  dismissMigration(dom)
  checkCopy(entry(dom))
  assert.equal(PIGGY_URL, 'https://github.com/CLICGGER-TYPES/piggy')
  const guide = findByAttr(entry(dom), 'href', PIGGY_URL)
  assert.equal(guide.getAttribute('rel'), 'noopener noreferrer')
  assert.equal(link(dom).disabled, false)
  link(dom).fire('click')
  await settle()
  assert.equal(calls.filter(c => c.method === 'POST' && c.url.includes('/external/')).length, 1)
  assert.equal(link(dom).disabled, true)
  assert.match(entry(dom).allText(), /已联动 piggy/)
  assert.doesNotMatch(contentOf(dom).allText(), /没连上|合并到桌面猪|拆开纸盒/)
  assert.ok(findByAttr(contentOf(dom), 'data-external-action', 'withdraw'))
})

test('本机未启动时在卡片内提示并允许重试，提示都在文案预算内', async () => {
  const { dom } = await mount({
    fetch: async url => url.endsWith('/external/connect') ? json({ ok: false, reason: 'missing-marker' }) : null,
  })
  openPanel(dom, 'settings')
  await settle()
  dismissMigration(dom)
  link(dom).fire('click')
  await settle()
  assert.match(entry(dom).allText(), /请先启动本机 piggy/)
  assert.equal(link(dom).disabled, false)
  for (const reason of ['disabled', 'missing-marker', 'work-unauthorized', 'queue-not-empty', 'busy', 'network']) {
    assert.ok(cjkCount(linkPrompt(reason)) <= MAX_COPY_CJK)
  }
})

test('旧桌面设置可以复制新版网址，不会把自己连到 DSH', async t => {
  const copied = []
  const original = Object.getOwnPropertyDescriptor(globalThis, 'navigator')
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { clipboard: { writeText: text => copied.push(text) } } })
  t.after(() => {
    if (original) Object.defineProperty(globalThis, 'navigator', original)
    else delete globalThis.navigator
  })
  const { dom, calls } = await mount({ status: SNAPSHOT, windowExtra: { __dshPiggyShell: { beginDrag() {} } } })
  openPanel(dom, 'settings')
  await settle()
  dismissMigration(dom)
  checkCopy(entry(dom))
  assert.equal(link(dom), undefined)
  findByAttr(entry(dom), 'data-piggy-copy', 'true').fire('click')
  await settle()
  assert.deepEqual(copied, [PIGGY_URL])
  assert.ok(!calls.some(c => c.url.includes('/external/')))
})

test('原生桌宠刚刚恢复时，切回由宿主确认余量，过时的条数不触发丢弃提示', async t => {
  const { runWithdraw } = await import('../../../src/client/external-runtime.js')
  const previous = globalThis.fetch
  t.after(() => { globalThis.fetch = previous })
  const session = { status: { workOnly: true, queued: 1 }, withdrawDiscard: false }
  let closed = 0
  const hooks = { repaint() {}, reload() {}, close() { closed++ }, bubble() {}, render() {} }
  globalThis.fetch = async (url, init) => {
    assert.equal(JSON.parse(init.body).discardQueue, false)
    return json({ ok: true })
  }
  await runWithdraw(session, hooks, false, false)
  assert.equal(closed, 1)
  assert.equal(session.withdrawDiscard, false)
  globalThis.fetch = async () => json({ ok: false, reason: 'queue-not-empty', queued: 3 })
  await runWithdraw(session, hooks, false, false)
  assert.equal(closed, 1)
  assert.equal(session.withdrawDiscard, true)
  assert.equal(session.status.queued, 3)
})

test('新装 DSH 的纸盒页可直接联动，无需先养一只旧版小猪', async () => {
  const { dom, calls } = await mount({
    status: { ok: true, hatched: false, pig: null },
    fetch: async url => url.endsWith('/external/connect') ? json({ ok: false, reason: 'missing-marker' }) : null,
  })
  openPanel(dom)
  await settle()
  dismissMigration(dom)
  checkCopy(entry(dom))
  assert.match(entry(dom).allText(), /无需拆盒/)
  assert.equal(link(dom).disabled, false)
  link(dom).fire('click')
  await settle()
  assert.deepEqual(calls.filter(c => c.method === 'POST').map(c => c.url), ['/dsh-piggy/external/connect'])
  assert.ok(findByAttr(contentOf(dom), 'data-action', 'hatch'))
})

test('首次打开面板显示一次迁移说明，关闭后可从设置重看；DSH 提供两个安全链接', async () => {
  const { dom, store } = await mount({ status: SNAPSHOT })
  openPanel(dom)
  await settle()
  let dialog = migration(dom)
  assert.ok(dialog)
  assert.match(dialog.allText(), /桌面版已迁移到 piggy。/)
  assert.match(dialog.allText(), /先导出旧存档，再到新版「设置 → 存档同步」导入。旧版仍可使用。/)
  assert.equal(findByAttr(dialog, 'href', PIGGY_RELEASES_URL).getAttribute('rel'), 'noopener noreferrer')
  assert.equal(findByAttr(dialog, 'href', PIGGY_QUARK_URL).getAttribute('rel'), 'noopener noreferrer')
  dismissMigration(dom)
  assert.equal(store.get(MIGRATION_NOTICE_KEY), 'dismissed')
  assert.equal(migration(dom), undefined)
  findByAttr(contentOf(dom), 'data-app', 'settings').fire('click')
  await settle()
  const guide = findByAttr(entry(dom), 'data-piggy-migration-guide', 'true')
  guide.fire('click')
  dialog = migration(dom)
  assert.ok(dialog, '设置入口允许再次查看迁移说明')
  dismissMigration(dom)
})

test('迁移说明不自动执行联动，旧桌面副本可复制两个固定地址', async t => {
  const copied = []
  const original = Object.getOwnPropertyDescriptor(globalThis, 'navigator')
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { clipboard: { writeText: text => copied.push(text) } } })
  t.after(() => {
    if (original) Object.defineProperty(globalThis, 'navigator', original)
    else delete globalThis.navigator
  })
  const { dom, calls } = await mount({ status: SNAPSHOT, windowExtra: { __dshPiggyShell: { beginDrag() {} } } })
  openPanel(dom, 'settings')
  await settle()
  const dialog = migration(dom)
  assert.ok(dialog)
  assert.ok(findByAttr(dialog, 'data-piggy-migration-copy', PIGGY_RELEASES_URL))
  assert.ok(findByAttr(dialog, 'data-piggy-migration-copy', PIGGY_QUARK_URL))
  findByAttr(dialog, 'data-piggy-migration-copy', PIGGY_RELEASES_URL).fire('click')
  await settle()
  assert.deepEqual(copied, [PIGGY_RELEASES_URL])
  globalThis.navigator.clipboard.writeText = async () => { throw new Error('clipboard unavailable') }
  findByAttr(dialog, 'data-piggy-migration-copy', PIGGY_QUARK_URL).fire('click')
  await settle()
  const manual = findByAttr(dialog, 'aria-label', '夸克网盘，手动复制地址')
  assert.equal(manual.value, PIGGY_QUARK_URL)
  assert.equal(manual.readOnly, true)
  dismissMigration(dom)
  assert.ok(!calls.some(c => c.url.includes('/external/connect')))
})
