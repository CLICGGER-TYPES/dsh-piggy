// @ts-check
import assert from 'node:assert/strict'
import { test } from 'node:test'

import {
  isValidInstallId, isValidMachineCode, loadRoomIdentity, machineCodeFromInstallId,
  readRecentServers, readPigId, recentServerLabel, rememberRecentServer,
} from '../../../src/client/identity-client.js'

function memoryStorage(initial = {}) {
  const values = new Map(Object.entries(initial))
  return {
    values,
    getItem: key => (values.has(key) ? values.get(key) : null),
    setItem: (key, value) => { values.set(key, String(value)) },
    removeItem: key => { values.delete(key) },
  }
}

test('机器码由 installId 稳定派生，格式可复制', () => {
  assert.equal(isValidInstallId('install-12345678'), true)
  assert.equal(isValidMachineCode('MC-2345-6789-ABCD'), true)
  assert.equal(isValidInstallId('short'), false)
  assert.equal(isValidMachineCode('MC-0000-0000-0000'), false)
  assert.match(machineCodeFromInstallId('install-12345678'), /^MC-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}$/u)
  assert.equal(machineCodeFromInstallId('install-12345678'), machineCodeFromInstallId('install-12345678'))
  assert.notEqual(machineCodeFromInstallId('install-12345678'), machineCodeFromInstallId('install-87654321'))
  assert.equal(machineCodeFromInstallId('bad'), '')
})

test('installId 持久化：同一存储重复读取不变，坏值会重建', () => {
  const storage = memoryStorage()
  const window = { localStorage: storage, piggyShell: { pigId: 'pig-1' } }
  const first = loadRoomIdentity({ window, randomUUID: () => 'install-test-0001' })
  const second = loadRoomIdentity({ window, randomUUID: () => 'install-other-0002' })
  assert.equal(first.installId, 'install-test-0001')
  assert.equal(second.installId, first.installId)
  assert.equal(second.machineCode, first.machineCode)
  assert.equal(second.pigId, 'pig-1')
  assert.equal(storage.values.get('dsh-piggy.room.installId.v1'), first.installId)

  const broken = memoryStorage({ 'dsh-piggy.room.installId.v1': 'bad' })
  const rebuilt = loadRoomIdentity({ window: { localStorage: broken }, randomUUID: () => 'install-rebuilt-01' })
  assert.equal(isValidInstallId(rebuilt.installId), true)
  assert.notEqual(rebuilt.installId, 'bad')
  assert.equal(broken.values.get('dsh-piggy.room.installId.v1'), rebuilt.installId)
})

test('pigId 可从面板 URL 的 ?pig= 取；没有也不阻塞', () => {
  const storage = memoryStorage({ 'dsh-piggy.room.installId.v1': 'install-12345678' })
  assert.equal(readPigId({ location: { search: '?pig=pig-url-1' } }), 'pig-url-1')
  assert.equal(readPigId({ location: { search: '?pig=bad id' } }), '')
  assert.equal(readPigId({ location: { search: '' } }), '')
  assert.equal(readPigId({}), '')
  const identity = loadRoomIdentity({ window: { localStorage: storage }, randomUUID: () => 'unused-install-01' })
  assert.equal(identity.pigId, '')
  assert.equal(identity.machineCode.length, 17)
})

test('最近服务器：最多 5 条、新的在前、同地址去重', () => {
  const storage = memoryStorage()
  const window = { localStorage: storage }
  for (let index = 1; index <= 7; index += 1) {
    rememberRecentServer({ protocol: 'http', address: '192.168.1.' + index, port: 47824 }, { window, now: index })
  }
  rememberRecentServer({ protocol: 'https', address: 'piggy.example.com', port: 443 }, { window, now: 8 })
  rememberRecentServer({ protocol: 'http', address: '192.168.1.7', port: 47824 }, { window, now: 9 })
  const list = readRecentServers({ window })
  assert.equal(list.length, 5)
  assert.deepEqual(list[0], { protocol: 'http', address: '192.168.1.7', port: 47824, at: 9 })
  assert.equal(list[1].address, 'piggy.example.com')
  assert.equal(recentServerLabel({ protocol: 'https', address: 'piggy.example.com', port: 443 }), 'https://piggy.example.com:443')
  assert.equal(readRecentServers({ window: { localStorage: memoryStorage({ 'dsh-piggy.room.recents.v1': 'not json' }) } }).length, 0)
})
