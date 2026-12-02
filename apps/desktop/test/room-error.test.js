// @ts-check
import assert from 'node:assert/strict'
import { test } from 'node:test'

import { roomClosedText, roomErrorText } from '../lib/room-error.js'

test('封禁/白名单/踢人/满房/限流/版本过旧都有玩家文案；未知原因不原样暴露', () => {
  assert.match(roomErrorText('banned-ip'), /网络/)
  assert.match(roomErrorText('banned-machine'), /设备/)
  assert.match(roomErrorText('banned-player'), /封禁/)
  assert.match(roomErrorText('not-whitelisted'), /白名单/)
  assert.match(roomErrorText('kicked'), /移出房间/)
  assert.match(roomErrorText('room-full'), /已满/)
  assert.match(roomErrorText('server-full'), /已满/)
  assert.match(roomErrorText('join-rate-limited'), /频繁/)
  assert.match(roomErrorText('rate-limited'), /频繁/)
  assert.match(roomErrorText('version-too-old'), /版本太旧/)
  assert.match(roomErrorText('identity-required'), /升级客户端/)
  assert.match(roomErrorText('maintenance'), /维护/)
  assert.equal(roomErrorText('internal-secret-detail', '稍后再试'), '稍后再试')
  assert.doesNotMatch(roomErrorText('internal-secret-detail', '稍后再试'), /internal/)
  assert.match(roomErrorText('fetch failed', '稍后再试'), /连不上服务器/)
})

test('房间关闭原因：被踢/被封/关房分开显示', () => {
  assert.match(roomClosedText('kicked'), /移出房间/)
  assert.match(roomClosedText('banned'), /封禁/)
  assert.match(roomClosedText('banned-ip'), /封禁/)
  assert.match(roomClosedText('room-closed'), /关闭/)
  assert.match(roomClosedText('connection-lost'), /断开/)
})
