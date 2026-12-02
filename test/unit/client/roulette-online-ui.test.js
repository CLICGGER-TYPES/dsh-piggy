// @ts-check
/** 联机大厅/牌桌的宿主接线：真实 client.js + 假房间，验证房主建房和事件驱动。 */
import assert from 'node:assert/strict'
import { test } from 'node:test'

import { applyAction, createMatch, publicView } from '../../../src/extensions/roulette/online.js'
import { mountRoulette } from '../../helpers/roulette.js'

/** 好友联机先查房间，状态是异步的；等几拍再断言。 */
async function openOnline(ui) {
  ui.click('data-op', 'friend-mode')
  await Promise.resolve()
  await Promise.resolve()
  await Promise.resolve()
}

function fakeRoom(options = {}) {
  const sent = []
  const listeners = {}
  let reply = 100
  let copied = 0
  const hosting = options.hosting ?? true
  const selfId = options.selfId ?? 'host-1'
  const players = options.players ?? [
    { id: 'host-1', name: '房主', host: true },
    { id: 'guest-1', name: '客人', host: false },
  ]
  return {
    sent,
    listeners,
    hosting,
    selfId,
    snapshot: {
      ok: true, inRoom: true, hosting, authority: options.authority ?? 'host', selfId,
      code: 'PIG-7K2M', caps: ['game'], gameEvents: [],
      players,
    },
    status() { return Promise.resolve(this.snapshot) },
    copy() { copied += 1; return Promise.resolve({ ok: true, invite: true }) },
    copied: () => copied,
    onUpdate(callback) { listeners.update = callback },
    onClosed(callback) { listeners.closed = callback },
    send(seq, op, data) {
      sent.push({ seq, op, data })
      reply += 1
      return Promise.resolve({ ok: true, version: 1, eventId: reply })
    },
    push(events) {
      listeners.update(Object.assign({}, this.snapshot, { gameEvents: events }))
    },
  }
}

test('好友联机：大厅显示房间与设置，房主建房后进入牌桌并扣本局底注', async () => {
  const ui = mountRoulette({ coins: 5000 })
  const room = fakeRoom()
  ui.app.room = room
  await openOnline(ui)
  await Promise.resolve()
  await Promise.resolve()
  assert.match(ui.text(), /PIG-7K2M/)
  assert.match(ui.text(), /房主客户端权威/)
  assert.match(ui.text(), /创建牌桌/)

  ui.click('data-op', 'online-create')
  const create = room.sent.find(entry => entry.op === 'create')
  assert.ok(create !== undefined)
  assert.equal(create.data.guestId, 'guest-1')
  assert.equal(create.data.settings.stake, 1000)

  room.push([{ id: 1, from: 'host-1', ext: 'roulette', op: 'create', data: create.data }])
  await Promise.resolve()
  await Promise.resolve()
  assert.match(ui.text(), /联机牌桌/)
  assert.equal(ui.wallet.coins, 4000, '首局底注真的扣了')
  assert.equal(room.sent.some(entry => entry.op === 'match-start'), true)
  assert.equal(room.sent.some(entry => entry.op === 'round-start'), true)
  assert.equal(JSON.stringify(room.sent).includes('"bullets"'), false)
})

test('公网持久房间：没有 host 标记时，按加入顺序第一位当房主并能开局', async () => {
  const ui = mountRoulette({ coins: 5000 })
  const room = fakeRoom({
    hosting: false, selfId: 'host-1', authority: 'server',
    players: [{ id: 'host-1', name: '联机A', host: false }, { id: 'guest-1', name: '联机B', host: false }],
  })
  ui.app.room = room
  await openOnline(ui)
  await Promise.resolve()
  await Promise.resolve()
  assert.match(ui.text(), /联机A（你） 房主/)
  assert.match(ui.text(), /联机B 客人/)
  assert.match(ui.text(), /创建牌桌/)
  ui.click('data-op', 'online-create')
  const create = room.sent.find(entry => entry.op === 'create')
  assert.ok(create !== undefined)
  assert.equal(create.data.guestId, 'guest-1')
})

test('公网持久房间：第二位玩家只等待，不能自己建房', async () => {
  const ui = mountRoulette({ coins: 5000 })
  const room = fakeRoom({
    hosting: false, selfId: 'guest-1', authority: 'server',
    players: [{ id: 'host-1', name: '联机A', host: false }, { id: 'guest-1', name: '联机B', host: false }],
  })
  ui.app.room = room
  await openOnline(ui)
  await Promise.resolve()
  await Promise.resolve()
  assert.match(ui.text(), /联机A 房主/)
  assert.match(ui.text(), /联机B（你） 客人/)
  assert.match(ui.text(), /等房主设置并创建牌桌/)
  assert.equal(ui.find('data-op', 'online-create'), null)
})

test('没有开局权威的房间：徽标与提示一致，两个人都没有建房按钮', async () => {
  const ui = mountRoulette({ coins: 5000 })
  const room = fakeRoom({
    hosting: false, selfId: 'host-1', authority: 'host',
    players: [{ id: 'host-1', name: '联机A', host: false }, { id: 'guest-1', name: '联机B', host: false }],
  })
  ui.app.room = room
  await openOnline(ui)
  await Promise.resolve()
  await Promise.resolve()
  assert.equal(ui.byClass('rt-badge').textContent, '没有开局权威')
  assert.match(ui.text(), /这个房间没有开局权威。/)
  assert.equal(ui.find('data-op', 'online-create'), null)
  assert.doesNotMatch(ui.text(), /创建牌桌/)
})

test('关房后重新入房：不再残留“联机房间已关闭”', async () => {
  const ui = mountRoulette({ coins: 5000 })
  const room = fakeRoom()
  ui.app.room = room
  await openOnline(ui)
  await Promise.resolve()
  await Promise.resolve()
  room.listeners.closed()
  room.push([])
  await Promise.resolve()
  await Promise.resolve()
  assert.doesNotMatch(ui.text(), /联机房间已关闭/)
  assert.match(ui.text(), /创建牌桌/)
})

test('没配权威的非持久房间：第一位玩家也不显示建房按钮', async () => {
  const ui = mountRoulette({ coins: 5000 })
  const room = fakeRoom({
    hosting: false, selfId: 'host-1', authority: 'host',
    players: [{ id: 'host-1', name: '联机A', host: true }, { id: 'guest-1', name: '联机B', host: false }],
  })
  ui.app.room = room
  await openOnline(ui)
  await Promise.resolve()
  await Promise.resolve()
  assert.equal(ui.byClass('rt-badge').textContent, '没有开局权威')
  assert.match(ui.text(), /这个房间没有开局权威。/)
  assert.equal(ui.find('data-op', 'online-create'), null)
})

test('没配权威的持久房间：只有一个人也先提示没有权威', async () => {
  const ui = mountRoulette({ coins: 5000 })
  const room = fakeRoom({
    hosting: false, selfId: 'host-1', authority: 'host',
    players: [{ id: 'host-1', name: '联机A', host: false }],
  })
  ui.app.room = room
  await openOnline(ui)
  await Promise.resolve()
  await Promise.resolve()
  assert.match(ui.text(), /这个房间没有开局权威。/)
  assert.doesNotMatch(ui.text(), /等另一位朋友进房间/)
})

test('局域网客人：房主带标记时继续等房主，不显示无权威提示', async () => {
  const ui = mountRoulette({ coins: 5000 })
  const room = fakeRoom({ hosting: false, selfId: 'guest-1', authority: 'host' })
  ui.app.room = room
  await openOnline(ui)
  await Promise.resolve()
  await Promise.resolve()
  assert.match(ui.text(), /等房主设置并创建牌桌/)
  assert.doesNotMatch(ui.text(), /这个房间没有开局权威/)
})

test('面板好友联机：先查房间，有好友才给进入大窗口', async () => {
  let big = 0
  const room = fakeRoom({ hosting: true, selfId: 'host-1' })
  const ui = mountRoulette({ coins: 5000, shellRoom: room, onBig: () => { big += 1 } })
  await openOnline(ui)
  assert.match(ui.text(), /检测到好友：客人/)
  assert.equal(big, 0, '不能一进来就开大窗口')
  ui.click('data-op', 'online-enter')
  assert.equal(big, 1, '选好好友后才开大窗口')
})

test('面板好友联机：房间里只有自己时复制邀请，不去开窗口', async () => {
  let big = 0
  const room = fakeRoom({ hosting: true, selfId: 'host-1', players: [{ id: 'host-1', name: '房主', host: true }] })
  const ui = mountRoulette({ coins: 5000, shellRoom: room, onBig: () => { big += 1 } })
  await openOnline(ui)
  assert.match(ui.text(), /等好友进来/)
  assert.equal(ui.find('data-op', 'online-copy') !== null, true)
  ui.click('data-op', 'online-copy')
  await Promise.resolve()
  await Promise.resolve()
  assert.equal(room.copied(), 1)
  assert.equal(big, 0)
})

test('面板好友联机：没有房间时不能进入联机', async () => {
  let big = 0
  const room = {
    status() { return Promise.resolve({ ok: true, inRoom: false }) },
    copy() { return Promise.resolve({ ok: false }) },
    onUpdate() {},
    onClosed() {},
  }
  const ui = mountRoulette({ coins: 5000, shellRoom: room, onBig: () => { big += 1 } })
  await openOnline(ui)
  assert.match(ui.text(), /还没联机/)
  assert.equal(ui.byClass('rt-online'), null, '没联机不能进好友联机页')
  assert.equal(big, 0, '没联机更不能开大窗口')
})

/** 进入联机牌桌：真实 client + 假房间，事件直接推给会话。 */
async function onlineTable(seat) {
  const ui = mountRoulette({ coins: 5000 })
  const room = fakeRoom({
    hosting: seat === 'host',
    selfId: seat === 'host' ? 'host-1' : 'guest-1',
  })
  ui.app.room = room
  await openOnline(ui)
  await Promise.resolve()
  await Promise.resolve()
  return { ui, room }
}

function onlineMatch() {
  return createMatch({
    matchId: 'm-ui', hostId: 'host-1', guestId: 'guest-1',
    lives: 3, format: 'bestOf3', stake: 1000, loadCount: 2,
  }, () => 0.25)
}

function pushView(room, id, op, view) {
  room.push([{ id, from: 'authority', ext: 'roulette', op, data: { op, view } }])
}

test('联机 host 视角：装弹只显示弹巢，转后整枪按 turn 朝向并隐藏孔内子弹', async () => {
  const { ui, room } = await onlineTable('host')
  const match = onlineMatch()
  pushView(room, 1, 'match-start', publicView(match))
  await Promise.resolve()

  assert.notEqual(ui.byClass('rt-board'), null, '装弹阶段显示弹巢')
  assert.equal(ui.byClass('rt-duel'), null, '装弹阶段不叠整枪')
  assert.equal(ui.all('data-chamber').length, 6, '六个弹巢都在')
  assert.equal(ui.all('data-chamber').every(node => node.disabled === false), true, '房主能点弹巢')
  assert.match(ui.text(), /对手 客人/, '联机比分/标题保留')
  assert.notEqual(ui.byClass('rt-livesbar'), null)
  assert.notEqual(ui.byClass('rt-meta'), null)
  assert.notEqual(ui.byClass('rt-dock'), null)

  const armed = applyAction(match, { from: 'host', seq: 1, op: 'arm' }, () => 0.25)
  assert.equal(armed.ok, true)
  const choice = armed.events[0].view
  pushView(room, 2, 'arm', Object.assign({}, choice, { turn: 'host' }))
  await Promise.resolve()

  assert.equal(ui.byClass('rt-board'), null, '转后不再显示弹巢')
  assert.equal(ui.all('data-chamber').length, 0, '转后没有弹孔')
  assert.equal(ui.byClass('rt-hole-bullet'), null, '转后不显示孔内子弹')
  assert.notEqual(ui.byClass('rt-duel'), null, '转后切整枪对峙')
  assert.notEqual(ui.byClass('rt-duel-you'), null, '轮到房主时枪口朝自己')
  assert.notEqual(ui.find('data-gun-state', 'spun'), null)
  assert.notEqual(ui.find('data-gun-art', 'revolver-spun-2c.png'), null)
  assert.match(ui.text(), /枪口朝你/)
  assert.match(ui.text(), /剩 2 发/)

  pushView(room, 3, 'arm', Object.assign({}, choice, { turn: 'guest' }))
  await Promise.resolve()
  assert.notEqual(ui.byClass('rt-duel-ai'), null, '轮到对手时枪口朝对手')
  assert.match(ui.text(), /枪口朝客人/)

  // 本局开过枪后切 3b；弹巢特写和孔内子弹都不能回来。
  match.chamber = match.bullets[0]
  match.turn = 'host'
  const shot = applyAction(match, { from: 'host', seq: 2, op: 'fire' }, () => 0.25)
  assert.equal(shot.ok, true)
  pushView(room, 4, 'hit', shot.events[0].view)
  await Promise.resolve()
  assert.notEqual(ui.find('data-gun-state', 'spent'), null, '开枪后显示 3b')
  assert.notEqual(ui.find('data-gun-art', 'revolver-smoke-3b.png'), null)
  assert.equal(ui.all('data-chamber').length, 0)
  assert.equal(ui.byClass('rt-hole-bullet'), null)
})

test('联机 guest 视角：turn=host/guest 都按本机座位映射枪口', async () => {
  const { ui, room } = await onlineTable('guest')
  const match = onlineMatch()
  pushView(room, 1, 'match-start', publicView(match))
  await Promise.resolve()

  assert.notEqual(ui.byClass('rt-board'), null, '装弹阶段显示弹巢')
  assert.equal(ui.all('data-chamber').length, 6)
  assert.equal(ui.all('data-chamber').every(node => node.disabled === true), true, '客人不能装弹')

  const armed = applyAction(match, { from: 'host', seq: 1, op: 'arm' }, () => 0.25)
  assert.equal(armed.ok, true)
  const choice = armed.events[0].view
  pushView(room, 2, 'arm', Object.assign({}, choice, { turn: 'host' }))
  await Promise.resolve()

  assert.notEqual(ui.byClass('rt-duel-ai'), null, '轮到房主时枪口朝房主')
  assert.match(ui.text(), /枪口朝房主/)
  assert.equal(ui.all('data-chamber').length, 0)
  assert.equal(ui.byClass('rt-hole-bullet'), null)

  pushView(room, 3, 'arm', Object.assign({}, choice, { turn: 'guest' }))
  await Promise.resolve()
  assert.notEqual(ui.byClass('rt-duel-you'), null, '轮到客人自己时枪口朝自己')
  assert.match(ui.text(), /枪口朝你/)
  assert.equal(ui.all('data-chamber').length, 0, '转后没有弹孔')
  assert.equal(ui.byClass('rt-hole-bullet'), null, '转后不显示孔内子弹')
})

test('联机牌桌：终局仍显示联机结算卡，不切整枪', async () => {
  const { ui, room } = await onlineTable('host')
  const match = onlineMatch()
  const start = publicView(match)
  pushView(room, 1, 'match-start', start)
  await Promise.resolve()

  const over = Object.assign({}, start, {
    stage: 'matchOver', turn: 'host', winner: 'host', outcome: 'host-win',
    settled: true, lastEvent: 'settled', pot: 2000,
  })
  pushView(room, 2, 'match-over', over)
  await Promise.resolve()
  assert.notEqual(ui.byClass('rt-result'), null, '终局仍是联机结算卡')
  assert.match(ui.text(), /你赢了/)
  assert.equal(ui.byClass('rt-duel'), null, '结算时不画整枪')
  assert.notEqual(ui.byClass('rt-dock'), null, '结算 dock 还在')
})
