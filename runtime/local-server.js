// @ts-check
/** 可选的本机工作事件接口：不开放游戏管理路由，也不依赖任何 agent 框架。 */
import { randomBytes, timingSafeEqual } from 'node:crypto'
import { createServer } from 'node:http'
import { join } from 'node:path'
import { readWorkJson, removeWorkFile, writeWorkJson } from './work-files.js'
import { WORK_EVENT_TYPES, WORK_EVENT_WINDOW_MS, workError } from './work-events.js'
import { acquireGameLock } from './owner-lock.js'
import { secureDirectory } from './work-directory.js'
export { secureDirectory } from './work-directory.js'

export const WORK_EVENT_BATCH_LIMIT = 256
const SINGLE_BODY_LIMIT = 16384
const BATCH_BODY_LIMIT = 262144

function send(response, status, body, headers = {}) {
  response.writeHead(status, { ...headers, 'content-type': 'application/json', 'cache-control': 'no-store' })
  response.end(JSON.stringify(body))
}

async function readJsonBody(request, limit) {
  const chunks = []
  let size = 0
  for await (const chunk of request) {
    size += chunk.length
    if (size > limit) throw workError('body too large', 413)
    chunks.push(chunk)
  }
  try { return JSON.parse(Buffer.concat(chunks).toString('utf8')) }
  catch { throw workError('invalid json') }
}

/** 兼容未实现 acceptWorkEvents 的精简/旧版 runtime，按输入顺序逐条回退。 */
async function fallbackBatch(runtime, events) {
  const results = []
  for (const raw of events) {
    const rawId = raw && typeof raw === 'object' && typeof raw.id === 'string' ? raw.id : ''
    try {
      const item = await runtime.acceptWorkEvent(raw)
      results.push({ ...(rawId ? { id: rawId } : {}), ...item })
    } catch (error) {
      const status = error?.status ?? 503
      if (status >= 500) throw error
      results.push({
        ok: false,
        ...(rawId ? { id: rawId } : {}),
        status,
        reason: error?.message ?? 'invalid work event',
      })
    }
  }
  return { ok: true, results }
}

export async function startWorkEventServer({ directory, runtime }) {
  await secureDirectory(directory)
  const release = acquireGameLock(join(directory, 'endpoint'))
  const token = randomBytes(32).toString('hex')
  const discoveryPath = join(directory, 'endpoint.json')
  let host = ''
  let closing = false
  const requests = new Set()

  async function handle(request, response) {
    if (closing) throw workError('work endpoint closing', 503)
    const counts = new Map()
    for (let index = 0; index < request.rawHeaders.length; index += 2) {
      const name = request.rawHeaders[index].toLowerCase()
      counts.set(name, (counts.get(name) ?? 0) + 1)
    }
    if (counts.has('origin') || counts.get('host') !== 1 || request.headers.host !== host) throw workError('forbidden', 403)
    const actual = Buffer.from(request.headers.authorization ?? '')
    const expected = Buffer.from(`Bearer ${token}`)
    if (counts.get('authorization') !== 1 || actual.length !== expected.length || !timingSafeEqual(actual, expected)) {
      throw workError('unauthorized', 401)
    }
    if (request.method === 'GET' && request.url === '/health') {
      return send(response, 200, { ok: true, role: 'piggy-work-events', version: 1,
        eventTypes: WORK_EVENT_TYPES, receiptWindowMs: WORK_EVENT_WINDOW_MS,
        batchLimit: WORK_EVENT_BATCH_LIMIT, acknowledgement: 'game-committed' })
    }
    if (request.method !== 'POST' || (request.url !== '/events' && request.url !== '/events/batch')) {
      throw workError('not found', 404)
    }
    if (counts.has('content-encoding') || counts.get('content-type') !== 1 ||
        !/^application\/json(?:\s*;\s*charset=utf-8)?$/i.test(request.headers['content-type'] ?? '')) {
      throw workError('json required', 415)
    }
    if (request.url === '/events') {
      const event = await readJsonBody(request, SINGLE_BODY_LIMIT)
      return send(response, 200, await runtime.acceptWorkEvent(event))
    }
    const payload = await readJsonBody(request, BATCH_BODY_LIMIT)
    if (!payload || typeof payload !== 'object' || Array.isArray(payload) ||
        Object.keys(payload).sort().join(',') !== 'events,version' || payload.version !== 1 ||
        !Array.isArray(payload.events) || payload.events.length === 0 || payload.events.length > WORK_EVENT_BATCH_LIMIT) {
      throw workError('invalid work event batch')
    }
    const out = typeof runtime.acceptWorkEvents === 'function'
      ? await runtime.acceptWorkEvents(payload.events)
      : await fallbackBatch(runtime, payload.events)
    const allRateLimited = Array.isArray(out?.results) && out.results.length > 0 &&
      out.results.every(item => item && item.ok === false && item.status === 429)
    if (allRateLimited) {
      return send(response, 429, { ok: false, reason: out.results[0].reason ?? 'work receipt capacity reached' }, { 'retry-after': '60' })
    }
    send(response, 200, out)
  }

  const server = createServer({ maxHeaderSize: 16384 }, (request, response) => {
    const task = handle(request, response).catch(error => {
      const status = error.status ?? 503
      // 收据容量是全局共享的；429 明确要求客户端退避，不要立刻重试。
      if (!response.headersSent && !response.destroyed) send(response, status,
        { ok: false, reason: error.status ? error.message : 'game commit unavailable' },
        status === 429 ? { 'retry-after': '60' } : {})
      request.resume()
    }).finally(() => requests.delete(task))
    requests.add(task)
  })
  server.requestTimeout = 10000
  server.headersTimeout = 10000
  server.timeout = 10000
  try {
    await new Promise((resolve, reject) => {
      server.once('error', reject)
      server.listen(0, '127.0.0.1', () => { server.off('error', reject); resolve(undefined) })
    })
  } catch (error) { release(); throw error }
  const address = server.address()
  if (!address || typeof address === 'string') throw new Error('work endpoint missing address')
  host = `127.0.0.1:${address.port}`
  try { writeWorkJson(discoveryPath, { version: 1, role: 'piggy-work-events', port: address.port, token, pid: process.pid }) }
  catch (error) { await new Promise(resolve => server.close(resolve)); release(); throw error }
  let closePromise
  let listenerStopped = false
  return {
    close() {
      if (closePromise) return closePromise
      closing = true
      closePromise = (async () => {
        if (!listenerStopped) {
          const stopped = new Promise((resolve, reject) => server.close(error => error ? reject(error) : resolve(undefined)))
          server.closeIdleConnections()
          await stopped
          listenerStopped = true
        }
        await Promise.allSettled([...requests])
        const discovery = readWorkJson(discoveryPath)
        if (discovery === null || discovery.token === token) removeWorkFile(discoveryPath)
        release()
      })().catch(error => { closePromise = null; throw error })
      return closePromise
    },
  }
}
