// @ts-check
/** 本机工作事件端点的 429 必须带 Retry-After，客户端才知道退避。 */
import assert from 'node:assert/strict'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'

import { startWorkEventServer } from '../../../runtime/local-server.js'

test('收据容量 429 返回 Retry-After: 60', async t => {
  const directory = mkdtempSync(join(tmpdir(), 'piggy-local-server-'))
  const server = await startWorkEventServer({
    directory,
    runtime: {
      async acceptWorkEvent() {
        throw Object.assign(new Error('work receipt capacity reached'), { status: 429 })
      },
    },
  })
  t.after(async () => { await server.close(); rmSync(directory, { recursive: true, force: true }) })
  const discovery = JSON.parse(readFileSync(join(directory, 'endpoint.json'), 'utf8'))
  const response = await fetch(`http://127.0.0.1:${discovery.port}/events`, {
    method: 'POST',
    headers: {
      authorization: `Bearer ${discovery.token}`,
      'content-type': 'application/json',
    },
    body: JSON.stringify({ type: 'work', source: 'dsh', id: 'x', at: Date.now() }),
  })
  assert.equal(response.status, 429)
  assert.equal(response.headers.get('retry-after'), '60')
  assert.deepEqual(await response.json(), { ok: false, reason: 'work receipt capacity reached' })
})

test('批量路由 /events/batch 校验、透传逐条结果并在 /health 声明 batchLimit', async t => {
  const directory = mkdtempSync(join(tmpdir(), 'piggy-local-server-batch-'))
  let batchCalls = 0
  const server = await startWorkEventServer({
    directory,
    runtime: {
      async acceptWorkEvent() { throw new Error('should use batch') },
      async acceptWorkEvents(events) {
        batchCalls += 1
        return {
          ok: true,
          results: events.map((ev, index) => index === 1
            ? { ok: true, id: ev.id, status: 'duplicate', disposition: 'applied' }
            : { ok: true, id: ev.id, status: 'applied', disposition: 'applied' }),
        }
      },
    },
  })
  t.after(async () => { await server.close(); rmSync(directory, { recursive: true, force: true }) })
  const discovery = JSON.parse(readFileSync(join(directory, 'endpoint.json'), 'utf8'))
  const base = `http://127.0.0.1:${discovery.port}`
  const headers = { authorization: `Bearer ${discovery.token}`, 'content-type': 'application/json' }
  const health = await (await fetch(`${base}/health`, { headers: { authorization: headers.authorization } })).json()
  assert.equal(health.batchLimit, 256)

  assert.equal((await fetch(`${base}/events/batch`, { method: 'POST', headers, body: JSON.stringify({ version: 1, events: [] }) })).status, 400)
  const response = await fetch(`${base}/events/batch`, {
    method: 'POST',
    headers,
    body: JSON.stringify({
      version: 1,
      events: [
        { version: 1, source: 'opencode', id: 'b1', type: 'tool', at: Date.now() },
        { version: 1, source: 'opencode', id: 'b2', type: 'tool', at: Date.now() },
      ],
    }),
  })
  assert.equal(response.status, 200)
  assert.equal(batchCalls, 1)
  const body = await response.json()
  assert.deepEqual(body, {
    ok: true,
    results: [
      { ok: true, id: 'b1', status: 'applied', disposition: 'applied' },
      { ok: true, id: 'b2', status: 'duplicate', disposition: 'applied' },
    ],
  })
})

test('/events/batch 全批 429 时返回 HTTP 429 与 Retry-After: 60', async t => {
  const directory = mkdtempSync(join(tmpdir(), 'piggy-local-server-batch429-'))
  const server = await startWorkEventServer({
    directory,
    runtime: {
      async acceptWorkEvent() { throw Object.assign(new Error('work receipt capacity reached'), { status: 429 }) },
      async acceptWorkEvents(events) {
        return {
          ok: true,
          results: events.map(ev => ({ ok: false, id: ev.id, status: 429, reason: 'owner work receipt capacity reached' })),
        }
      },
    },
  })
  t.after(async () => { await server.close(); rmSync(directory, { recursive: true, force: true }) })
  const discovery = JSON.parse(readFileSync(join(directory, 'endpoint.json'), 'utf8'))
  const response = await fetch(`http://127.0.0.1:${discovery.port}/events/batch`, {
    method: 'POST',
    headers: { authorization: `Bearer ${discovery.token}`, 'content-type': 'application/json' },
    body: JSON.stringify({ version: 1, events: [{ version: 1, source: 'opencode', id: 'b1', type: 'tool', at: Date.now() }] }),
  })
  assert.equal(response.status, 429)
  assert.equal(response.headers.get('retry-after'), '60')
})
