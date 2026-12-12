// @ts-check
import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'

import { detectDesktop, readEndpoints } from '../../../adapters/dsh/external-discovery.js'

function fixture(t) {
  const home = mkdtempSync(join(tmpdir(), 'piggy-discovery-'))
  t.after(() => rmSync(home, { recursive: true, force: true }))
  const directory = join(home, 'work-endpoint')
  mkdirSync(directory)
  mkdirSync(join(home, 'dsh-piggy'))
  const marker = { version: 1, pid: process.pid, userData: home, appVersion: '1', gameVersion: '1', stateVersion: 15,
    external: { enabled: true, workEndpointDir: directory } }
  const endpoint = { version: 1, pid: process.pid, role: 'piggy-work-events', port: 12345, token: 'a'.repeat(64) }
  const health = { ok: true, version: 1, client: 'piggy', role: endpoint.role, batchLimit: 256 }
  const requests = []
  async function detect(status = 200) {
    writeFileSync(join(home, 'dsh-piggy', 'desktop-app.json'), JSON.stringify(marker))
    writeFileSync(join(directory, 'endpoint.json'), JSON.stringify(endpoint))
    return detectDesktop({ homes: [home], fetch: async (url, options) => {
      requests.push([url, options.method, options.headers.authorization])
      return Response.json(health, { status })
    } })
  }
  return { marker, endpoint, health, requests, detect }
}

test('原生 piggy 只探测带令牌的工作接口，重读令牌也不要求 pair.json', async t => {
  const { marker, endpoint, requests, detect } = fixture(t)
  Object.assign(marker, { client: 'piggy' })
  const result = await detect()
  assert.equal(result.ok, true)
  assert.equal(result.target.workOnly, true)
  assert.equal(result.health.client, 'piggy')
  assert.equal(result.health.batchLimit, 256)
  assert.equal(result.pair, null)
  assert.deepEqual(requests, [['http://127.0.0.1:12345/health', 'GET', 'Bearer ' + endpoint.token]])
  assert.deepEqual(readEndpoints(marker), { pair: null, work: result.work })
})

test('工作接口可单独发布，声明配对的旧版缺文件时仍拒绝降级', async t => {
  const { marker, health, detect } = fixture(t)
  delete health.client
  assert.equal((await detect()).target.workOnly, true)
  Object.assign(marker.external, { pair: true })
  assert.equal((await detect()).reason, 'no-pair')
  health.client = 'piggy'
  assert.equal((await detect()).target.workOnly, true)
})

test('原生联动拒绝关闭、PID 不符、令牌错误和错误的接口身份', async t => {
  const { marker, endpoint, health, requests, detect } = fixture(t)
  Object.assign(endpoint, { client: 'piggy' })
  marker.external.enabled = false
  assert.equal((await detect()).reason, 'disabled')
  marker.external.enabled = true
  endpoint.pid += 1
  assert.equal((await detect()).reason, 'no-work')
  endpoint.pid = process.pid
  endpoint.token = 'invalid'
  assert.equal((await detect()).reason, 'no-work')
  assert.equal(requests.length, 0)
  endpoint.token = 'b'.repeat(64)
  assert.equal((await detect(401)).reason, 'work-unauthorized')
  health.role = 'piggy-pair'
  assert.equal((await detect()).reason, 'work-unhealthy')
})
