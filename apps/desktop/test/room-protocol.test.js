// @ts-check
import assert from 'node:assert/strict'
import { test } from 'node:test'

import { generateRoomCode, normalizeRoomCode } from '../lib/room-code.js'
import {
  ROOM_MAX_PLAYERS, normalizeEmote, normalizePosition, normalizeProfile, parseRoomInput, publicPlayer,
} from '../lib/room-protocol.js'
import { broadcastAddress, discoveryBroadcasts, discoveryProbe, discoveryReply } from '../lib/room-discovery.js'

test('房间码只用不易混淆的字符，并接受常见写法', () => {
  assert.equal(generateRoomCode(() => Buffer.from([0, 1, 31, 32])), '23Z2')
  assert.equal(generateRoomCode(() => Buffer.from([255, 254, 100, 60])), 'ZY6W')
  assert.equal(normalizeRoomCode('7k2m'), '7K2M')
  assert.equal(normalizeRoomCode('PIG-7K2M'), '7K2M')
  assert.equal(normalizeRoomCode(' pig 7k2m '), '7K2M')
  assert.equal(normalizeRoomCode('PIG-0000'), null)
  assert.equal(normalizeRoomCode('ABC'), null)
  assert.equal(normalizeRoomCode('ABCDE'), null)
  assert.equal(normalizeRoomCode(null), null)
  assert.ok(ROOM_MAX_PLAYERS >= 8)
})

test('玩家外观只保留房间需要的字段，并对长度/路径做边界检查', () => {
  const profile = normalizeProfile({
    name: '  猪猪   大王  ', level: 60, stage: 'piglet',
    art: 'pigs/base/piglet/idle.png?v=abc123', emoji: '🐖', size: 9, label: '小猪',
  })
  assert.deepEqual(profile, {
    name: '猪猪 大王', level: 60, stage: 'piglet',
    art: 'pigs/base/piglet/idle.png?v=abc123', emoji: '🐖', size: 1.6, label: '小猪',
    mood: '', moodLabel: '',
    care: { satiety: 60, cleanliness: 60, happiness: 60 },
    actions: {
      feed: { ready: true, waitSeconds: 0, blocked: null },
      bathe: { ready: true, waitSeconds: 0, blocked: null },
      play: { ready: true, waitSeconds: 0, blocked: null },
      pet: { ready: true, waitSeconds: 0, blocked: null },
    },
    status: {
      level: { level: 1, percent: 0, toNext: 0, maxed: false, titleEmoji: '', titleLabel: '' },
      health: 5, healthPercent: 100, maxHealth: 5,
      traits: { intel: 0, charm: 0, strong: 0 },
      weight: '', bodyWeight: null, mood: '', moodLabel: '', illness: null,
    },
    card: { birthday: '', zodiac: null, personality: null, catchphrase: '', motto: '', counts: null },
  })
  assert.throws(() => normalizeProfile({ name: '   ', level: 1 }))
  assert.throws(() => normalizeProfile({ name: '猪', level: 0 }))
  assert.throws(() => normalizeProfile({ name: '猪', level: 1.5 }))
  assert.equal(normalizeProfile({ name: '猪', level: 1, art: '../../etc/passwd' }).art, '')
  assert.equal(normalizeProfile({ name: '猪', level: 1, art: 'custom-mine' }).art, 'custom-mine')
  assert.equal(normalizeProfile({ name: '猪', level: 1, stage: 'BAD STAGE' }).stage, 'piglet')
  const actions = normalizeProfile({
    name: '猪', level: 1,
    actions: {
      feed: { ready: false, waitSeconds: 9999, blocked: 'away' },
      play: { ready: false, waitSeconds: 3, blocked: 'hungry' },
      bathe: { ready: false, waitSeconds: 2, blocked: 'nonsense' },
      pet: { ready: true, waitSeconds: 4, blocked: 'away' },
    },
  }).actions
  assert.deepEqual(actions.feed, { ready: false, waitSeconds: 3600, blocked: 'away' })
  assert.deepEqual(actions.play, { ready: false, waitSeconds: 3, blocked: 'hungry' })
  assert.deepEqual(actions.bathe, { ready: false, waitSeconds: 2, blocked: null })
  assert.deepEqual(actions.pet, { ready: true, waitSeconds: 4, blocked: 'away' })
})

test('位置与表情只接受房间支持的取值', () => {
  assert.deepEqual(normalizePosition(-3, -1, -1), { x: 0, y: 0, facing: -1 })
  assert.deepEqual(normalizePosition(3, 2, 1), { x: 1, y: 1, facing: 1 })
  assert.deepEqual(normalizePosition(0.4567, 0.2, 0), { x: 0.457, y: 0.2, facing: 1 })
  assert.throws(() => normalizePosition(Number.NaN, 0.2, 1))
  assert.throws(() => normalizePosition(0.5, Number.NaN, 1))
  assert.equal(normalizeEmote('wave'), 'wave')
  assert.equal(normalizeEmote('pat'), 'pat')
  assert.equal(normalizeEmote('explode'), '')
})

test('加入输入支持房间码、局域网/公网地址、域名和 HTTPS 邀请串', () => {
  assert.deepEqual(parseRoomInput('7K2M'), { ok: true, code: '7K2M' })
  assert.equal(parseRoomInput('PIG-0000').ok, false)
  assert.deepEqual(parseRoomInput('piggy://192.168.1.20:53421#PIG-7K2M'),
    { ok: true, code: '7K2M', address: '192.168.1.20', port: 53421, protocol: 'http' })
  assert.deepEqual(parseRoomInput('piggy://8.8.8.8:53421#PIG-7K2M'),
    { ok: true, code: '7K2M', address: '8.8.8.8', port: 53421, protocol: 'http' })
  assert.deepEqual(parseRoomInput('piggys://piggy.example.com:443#PIG-7K2M'),
    { ok: true, code: '7K2M', address: 'piggy.example.com', port: 443, protocol: 'https' })
  assert.deepEqual(parseRoomInput('https://piggy.example.com/#PIG-7K2M'),
    { ok: true, code: '7K2M', address: 'piggy.example.com', port: 443, protocol: 'https' })
  assert.deepEqual(parseRoomInput('http://203.0.113.8:47824/#PIG-7K2M'),
    { ok: true, code: '7K2M', address: '203.0.113.8', port: 47824, protocol: 'http' })
  assert.equal(parseRoomInput('piggy://192.168.1.20:99999#PIG-7K2M').ok, false)
  assert.equal(parseRoomInput('piggy://999.1.1.1:53421#PIG-7K2M').ok, false)
  assert.equal(parseRoomInput('https://piggy.example.com/path/#PIG-7K2M').ok, false)
  assert.equal(parseRoomInput('http://0.0.0.0:47824/#PIG-7K2M').ok, false)
  assert.equal(parseRoomInput('http://255.255.255.255:47824/#PIG-7K2M').ok, false)
  assert.equal(parseRoomInput('https://user:pass@piggy.example.com/#PIG-7K2M').ok, false)
})

test('房间广播地址按网卡子网计算，发现报文格式固定', () => {
  assert.equal(broadcastAddress('192.168.1.20', '255.255.255.0'), '192.168.1.255')
  assert.equal(broadcastAddress('10.1.2.3', '255.255.0.0'), '10.1.255.255')
  assert.equal(broadcastAddress('bad', '255.255.255.0'), null)
  assert.deepEqual(discoveryBroadcasts({
    lo: [{ address: '127.0.0.1', family: 'IPv4', internal: true, netmask: '255.0.0.0' }],
    wifi: [{ address: '192.168.1.20', family: 'IPv4', internal: false, netmask: '255.255.255.0' }],
    eth: [{ address: '10.0.0.5', family: 'IPv4', internal: false, netmask: '255.255.0.0' }],
    v6: [{ address: 'fe80::1', family: 'IPv6', internal: false, netmask: 'ffff::' }],
  }), ['192.168.1.255', '10.0.255.255'])
  assert.equal(discoveryProbe('7K2M'), 'PIGGYROOM/1 7K2M')
  assert.equal(discoveryReply(53421), 'PIGGYROOM/1 53421')
  assert.equal(discoveryReply(53421, '192.168.1.20'), 'PIGGYROOM/1 53421 192.168.1.20')
})

test('公开玩家视图不包含 token 或 clientId', () => {
  const view = publicPlayer({
    id: 'p1', clientId: 'private', token: 'secret', name: '猪猪', level: 9,
    stage: 'piglet', art: '', emoji: '🐖', size: 1, label: '', x: 0.5, y: 0.3, facing: 1,
    emote: '', emoteTarget: null, emoteAt: 0, host: true,
  })
  assert.equal(view.id, 'p1')
  assert.equal(view.host, true)
  assert.equal(view.y, 0.3)
  assert.equal('token' in view, false)
  assert.equal('clientId' in view, false)
})

test('加入页两字段：地址 + 房间码；完整邀请串仍可粘贴', async () => {
  const { formatInvite, formatServerAddress, normalizeIdentity, parseJoinFields, parseServerAddress } = await import('../lib/room-protocol.js')
  assert.deepEqual(parseJoinFields('192.168.1.20:47824', 'PIG-7K2M'),
    { ok: true, code: '7K2M', address: '192.168.1.20', port: 47824, protocol: 'http' })
  assert.deepEqual(parseJoinFields('https://piggy.example.com', '7k2m'),
    { ok: true, code: '7K2M', address: 'piggy.example.com', port: 443, protocol: 'https' })
  assert.deepEqual(parseJoinFields('piggy.example.com:443', '7K2M'),
    { ok: true, code: '7K2M', address: 'piggy.example.com', port: 443, protocol: 'https' })
  assert.deepEqual(parseJoinFields('', '7K2M'), { ok: true, code: '7K2M' })
  assert.deepEqual(parseJoinFields('', 'piggy://192.168.1.20:53421#PIG-7K2M'),
    { ok: true, code: '7K2M', address: '192.168.1.20', port: 53421, protocol: 'http' })
  assert.deepEqual(parseJoinFields('https://piggy.example.com/#PIG-7K2M', ''),
    { ok: true, code: '7K2M', address: 'piggy.example.com', port: 443, protocol: 'https' })
  assert.deepEqual(parseJoinFields('https://piggy.example.com/#PIG-7K2M', 'PIG-7K2M').code, '7K2M')
  assert.equal(parseJoinFields('https://piggy.example.com/#PIG-7K2M', 'PIG-ABCD').ok, false)
  assert.equal(parseJoinFields('https://piggy.example.com/#PIG-7K2M', 'PIG-ABCD').reason.includes('不一致'), true)
  assert.equal(parseJoinFields('', '').ok, false)
  assert.equal(parseJoinFields('192.168.1.20', '7K2M').ok, false)
  assert.equal(parseJoinFields('192.168.1.20:47824', '').ok, false)
  assert.equal(parseJoinFields('ftp://piggy.example.com', '7K2M').ok, false)

  assert.deepEqual(parseServerAddress('https://piggy.example.com'), { ok: true, address: 'piggy.example.com', port: 443, protocol: 'https' })
  assert.deepEqual(parseServerAddress('http://203.0.113.8:47824'), { ok: true, address: '203.0.113.8', port: 47824, protocol: 'http' })
  assert.equal(formatServerAddress({ protocol: 'https', address: 'piggy.example.com', port: 443 }), 'https://piggy.example.com')
  assert.equal(formatServerAddress({ protocol: 'http', address: '192.168.1.20', port: 47824 }), 'http://192.168.1.20:47824')

  const invite = formatInvite({ protocol: 'https', address: 'piggy.example.com', port: 443, code: '7K2M' })
  assert.equal(invite, 'piggys://piggy.example.com:443#PIG-7K2M')
  assert.deepEqual(parseRoomInput(invite),
    { ok: true, code: '7K2M', address: 'piggy.example.com', port: 443, protocol: 'https' })
  assert.equal(formatInvite({ protocol: 'http', address: '0.0.0.0', port: 47824, code: '7K2M' }), '')
})

test('软身份只接受固定字段；格式不对整块丢弃', async () => {
  const { normalizeIdentity } = await import('../lib/room-protocol.js')
  assert.deepEqual(normalizeIdentity({
    v: 1, installId: 'install-12345678', machineCode: 'mc-2345-6789-abcd', pigId: 'pig-1',
  }), {
    v: 1, installId: 'install-12345678', machineCode: 'MC-2345-6789-ABCD', pigId: 'pig-1',
  })
  assert.deepEqual(normalizeIdentity({
    v: 1, installId: 'install-12345678', machineCode: 'MC-2345-6789-ABCD',
  }), {
    v: 1, installId: 'install-12345678', machineCode: 'MC-2345-6789-ABCD', pigId: '',
  })
  assert.equal(normalizeIdentity(null), null)
  assert.equal(normalizeIdentity({ v: 2, installId: 'install-12345678', machineCode: 'MC-2345-6789-ABCD' }), null)
  assert.equal(normalizeIdentity({ v: 1, installId: 'short', machineCode: 'MC-2345-6789-ABCD' }), null)
  assert.equal(normalizeIdentity({ v: 1, installId: 'install-12345678', machineCode: 'nope' }), null)
})
