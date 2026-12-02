// @ts-check
import assert from 'node:assert/strict'
import { createServer } from 'node:http'
import { test } from 'node:test'

import { createRoomClient } from '../lib/room-client.js'
import { startRoomServer } from '../lib/room-server.js'

const PROFILE = { name: '猪猪', level: 60, stage: 'piglet', art: '', size: 1 }
const IDENTITY = { v: 1, installId: 'install-12345678', machineCode: 'MC-2345-6789-ABCD', pigId: 'pig-1' }

/**
 * 最小假房间服务：可配置 capabilities 和 join 返回，记录 join body。
 * @param {{capabilities?: any, capabilitiesStatus?: number, joinStatus?: number, joinBody?: any}} [options]
 */
async function fakeServer(options = {}) {
  const joins = []
  const server = createServer((request, response) => {
    const chunks = []
    request.on('data', chunk => chunks.push(chunk))
    request.on('end', () => {
      const body = chunks.length === 0 ? null : JSON.parse(Buffer.concat(chunks).toString('utf8'))
      const send = (status, payload) => {
        response.writeHead(status, { 'content-type': 'application/json; charset=utf-8' })
        response.end(JSON.stringify(payload))
      }
      if (request.method === 'GET' && request.url === '/v1/room/capabilities') {
        if (options.capabilitiesStatus !== undefined && options.capabilitiesStatus !== 200) {
          send(options.capabilitiesStatus, { ok: false, reason: 'not-found' })
          return
        }
        send(200, options.capabilities ?? { ok: true, protocol: 2, features: ['identity', 'moderation'] })
        return
      }
      if (request.method === 'POST' && request.url === '/v1/room/join') {
        joins.push(body)
        if (options.joinStatus !== undefined && options.joinStatus !== 200) {
          send(options.joinStatus, options.joinBody ?? { ok: false, reason: 'banned-machine' })
          return
        }
        send(200, {
          ok: true, token: 'a'.repeat(64), playerId: 'p1', version: 1,
          room: { code: body.code, version: 1, caps: ['game'], authority: 'server' },
          players: [{ id: 'p1', name: body.profile.name, level: body.profile.level, host: true, x: 0.5, y: 0.2, facing: 1 }],
        })
        return
      }
      if (request.method === 'POST' && request.url === '/v1/room/leave') {
        send(200, { ok: true })
        return
      }
      send(404, { ok: false, reason: 'not-found' })
    })
  })
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve))
  const address = server.address()
  const port = address !== null && typeof address === 'object' ? address.port : 0
  return {
    baseUrl: `http://127.0.0.1:${port}`,
    joins,
    close: () => new Promise(resolve => server.close(() => resolve(undefined))),
  }
}

test('新服务端：capabilities 声明 identity 时 join 携带软身份', async () => {
  const server = await fakeServer()
  const client = createRoomClient({ baseUrl: server.baseUrl, code: '7K2M', profile: PROFILE, identity: IDENTITY })
  try {
    const joined = await client.join()
    assert.equal(joined.ok, true)
    assert.equal(client.identitySupported, true)
    assert.equal(server.joins.length, 1)
    assert.deepEqual(server.joins[0].identity, IDENTITY)
    assert.deepEqual(Object.keys(server.joins[0]).sort(), ['clientId', 'code', 'identity', 'profile'])
  } finally {
    await client.close()
    await server.close()
  }
})

test('老服务端：capabilities 404 时不发 identity，join 仍成功', async () => {
  const server = await fakeServer({ capabilitiesStatus: 404 })
  const client = createRoomClient({ baseUrl: server.baseUrl, code: '7K2M', profile: PROFILE, identity: IDENTITY })
  try {
    const joined = await client.join()
    assert.equal(joined.ok, true)
    assert.equal(client.identitySupported, false)
    assert.equal(server.joins.length, 1)
    assert.equal('identity' in server.joins[0], false)
    assert.deepEqual(Object.keys(server.joins[0]).sort(), ['clientId', 'code', 'profile'])
  } finally {
    await client.close()
    await server.close()
  }
})

test('真实 0.2.0 房间服务：带 identity 的客户端探测 404 后按老请求加入', async () => {
  const server = await startRoomServer({ code: '7K2M', listenAddress: '127.0.0.1' })
  const client = createRoomClient({
    baseUrl: `http://127.0.0.1:${server.status().port}`,
    code: '7K2M', profile: PROFILE, identity: IDENTITY,
  })
  try {
    const joined = await client.join()
    assert.equal(joined.ok, true)
    assert.equal(client.identitySupported, false)
    assert.equal(joined.players.length, 1)
  } finally {
    await client.close()
    await server.close()
  }
})

test('能力探测异常不阻塞加入；join 仍按老请求发送', async () => {
  const server = await fakeServer({ capabilitiesStatus: 500 })
  const client = createRoomClient({ baseUrl: server.baseUrl, code: '7K2M', profile: PROFILE, identity: IDENTITY })
  try {
    const joined = await client.join()
    assert.equal(joined.ok, true)
    assert.equal('identity' in server.joins[0], false)
  } finally {
    await client.close()
    await server.close()
  }
})
