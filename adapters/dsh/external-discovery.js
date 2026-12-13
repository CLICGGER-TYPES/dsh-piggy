// @ts-check
/**
 * 本机发现先验证工作接口。原生 piggy 只收事件，Electron 的面板和合并另需配对。
 *
 * @module dsh-piggy/adapters/dsh/external-discovery
 */

import { join } from 'node:path'

import { desktopMarkerPaths, pidAlive, readJson } from './external-files.js'

const ROLE_PAIR = 'piggy-pair'
const ROLE_WORK = 'piggy-work-events'

function endpointOk(value, role, pid) {
  return value !== null && typeof value === 'object' && value.version === 1 && value.role === role &&
    Number.isSafeInteger(value.port) && value.port > 0 && value.port < 65536 &&
    typeof value.token === 'string' && /^[a-f0-9]{64}$/.test(value.token) && value.pid === pid
}

function markerOk(value) {
  return value !== null && typeof value === 'object' && value.version === 1 &&
    Number.isSafeInteger(value.pid) &&
    value.external !== null && typeof value.external === 'object' &&
    typeof value.external.enabled === 'boolean' && typeof value.external.workEndpointDir === 'string' &&
    value.external.workEndpointDir.length > 0 &&
    (value.external.pair !== true || value.client === 'piggy' ||
      (typeof value.appVersion === 'string' && typeof value.gameVersion === 'string' &&
        Number.isSafeInteger(value.stateVersion) && typeof value.userData === 'string'))
}

/** 读取所有应用标记，返回第一份仍存活且结构有效的。 */
export function readMarkers(options = {}) {
  const paths = options.markerPaths ?? desktopMarkerPaths(options.homes)
  const failures = []
  for (const path of paths) {
    const read = readJson(path)
    if (!read.ok) { failures.push({ path, reason: read.reason }); continue }
    if (!markerOk(read.value)) { failures.push({ path, reason: 'schema' }); continue }
    if (!pidAlive(read.value.pid)) { failures.push({ path, reason: 'stale' }); continue }
    return { ok: true, marker: read.value, path, failures }
  }
  return { ok: false, marker: null, path: null, failures }
}

async function getJson(fetchImpl, url, token, timeoutMs) {
  const response = await fetchImpl(url, {
    method: 'GET', redirect: 'error',
    headers: { authorization: `Bearer ${token}` },
    signal: AbortSignal.timeout(timeoutMs),
  })
  const text = await response.text()
  let body = null
  try { body = text === '' ? null : JSON.parse(text) } catch { body = null }
  return { status: response.status, body }
}

function address(entry) {
  return { base: `http://127.0.0.1:${entry.port}`, token: entry.token, pid: entry.pid }
}

function endpointFiles(marker) {
  const directory = marker?.external?.workEndpointDir
  if (!directory || marker.external.enabled !== true) return null
  const entry = readJson(join(directory, 'endpoint.json')).value
  if (!endpointOk(entry, ROLE_WORK, marker.pid)) return null
  const work = address(entry)
  const native = marker.client === 'piggy' || marker.external.client === 'piggy' || entry.client === 'piggy'
  if (native || marker.external.pair === false) return { work, pair: null, missingPair: false }
  const file = readJson(join(directory, 'pair.json'))
  const pair = endpointOk(file.value, ROLE_PAIR, marker.pid) ? address(file.value) : null
  const missingPair = pair === null && (marker.external.pair === true || file.reason !== 'missing')
  return { work, pair, missingPair }
}

/** 401 后重读同一进程的令牌。声明了配对却缺少文件时，须重新发现并验证身份。 */
export function readEndpoints(marker) {
  const files = endpointFiles(marker)
  return !files || files.missingPair ? null : { pair: files.pair, work: files.work }
}

/**
 * @param {{fetch?:typeof fetch, markerPaths?:string[], homes?:string[], now?:()=>number, timeoutMs?:number}} options
 */
export async function detectDesktop(options = {}) {
  const fetchImpl = options.fetch ?? globalThis.fetch
  const timeoutMs = options.timeoutMs ?? 3000
  const found = readMarkers(options)
  if (!found.ok) {
    const stale = found.failures.some(entry => entry.reason === 'stale')
    return { ok: false, reason: stale ? 'stale-marker' : 'missing-marker', failures: found.failures }
  }
  const marker = found.marker
  if (marker.external.enabled !== true) return { ok: false, reason: 'disabled', marker }
  const files = endpointFiles(marker)
  if (!files) return { ok: false, reason: 'no-work', marker }
  const { work, missingPair } = files
  let health
  try { health = await getJson(fetchImpl, `${work.base}/health`, work.token, timeoutMs) }
  catch (error) {
    return { ok: false, reason: missingPair ? 'no-pair' : 'work-unreachable', detail: error instanceof Error ? error.message : String(error), marker }
  }
  if (health.status !== 200 || health.body?.ok !== true || health.body?.role !== ROLE_WORK ||
      (health.body.version !== undefined && health.body.version !== 1)) {
    return { ok: false, reason: health.status === 401 ? 'work-unauthorized' : 'work-unhealthy', status: health.status, marker }
  }
  // 有些原生客户端只在 /health 标明身份。旧版配对损坏时不能静默降级。
  if (missingPair && health.body.client !== 'piggy') return { ok: false, reason: 'no-pair', marker }
  const pair = health.body.client === 'piggy' ? null : files.pair
  let info = null
  if (pair) {
    let response
    try { response = await getJson(fetchImpl, `${pair.base}/pair/info`, pair.token, timeoutMs) }
    catch (error) { return { ok: false, reason: 'pair-unreachable', detail: error instanceof Error ? error.message : String(error), marker } }
    if (response.status !== 200 || response.body?.ok !== true || response.body?.role !== ROLE_PAIR) {
      return { ok: false, reason: response.status === 401 ? 'pair-unauthorized' : 'pair-unhealthy', status: response.status, marker }
    }
    info = response.body
  }
  return {
    ok: true, marker, markerPath: found.path, health: health.body, pair, work, info,
    target: {
      pid: marker.pid,
      appVersion: typeof marker.appVersion === 'string' ? marker.appVersion : '',
      gameVersion: typeof marker.gameVersion === 'string' ? marker.gameVersion : '',
      stateVersion: Number.isSafeInteger(marker.stateVersion) ? marker.stateVersion : 0,
      workOnly: pair === null,
      mergeRulesVersion: Number.isInteger(info?.mergeRulesVersion) ? info.mergeRulesVersion : pair ? 1 : 0,
      runtimeId: null,
      epoch: null,
      summary: info?.summary ?? null,
      hasPig: info?.hasPig === true,
      busy: info?.busy === true,
    },
  }
}
