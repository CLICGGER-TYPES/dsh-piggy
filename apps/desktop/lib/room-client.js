// @ts-check
/** 房间客户端：配对、长轮询、位置/表情更新。token 只留在闭包里。 */
import { randomUUID } from 'node:crypto'

import { normalizeRoomCode } from './room-code.js'
import { normalizeIdentity, normalizeProfile, validRoomHost } from './room-protocol.js'

/**
 * @param {{baseUrl:string,code:string,profile:any,identity?:any,clientId?:string,fetch?:typeof globalThis.fetch}} options
 */
export function createRoomClient({ baseUrl, code, profile, identity = null, clientId = randomUUID(), fetch = globalThis.fetch }) {
  const base = new URL(baseUrl)
  const valid = (base.protocol === 'http:' || base.protocol === 'https:') && validRoomHost(base.hostname)
  if (!valid || base.username !== '' || base.password !== '' || base.search !== '' || base.hash !== '' || base.pathname !== '/') {
    throw new TypeError('room client requires an HTTP or HTTPS endpoint with a valid host')
  }
  const roomCode = normalizeRoomCode(code)
  if (roomCode === null) throw new TypeError('room client code is invalid')
  const self = normalizeProfile(profile)
  const softIdentity = normalizeIdentity(identity)
  /** @type {Promise<{protocol:number,features:string[]}|null>|null} */
  let capabilityProbe = null
  let identitySupported = false
  let token = null
  let playerId = null
  let version = 1
  let rev = 0
  let tail = Promise.resolve()

  function serialize(operation) {
    const task = tail.then(operation)
    tail = task.then(() => undefined, () => undefined)
    return task
  }

  async function request(path, body, authenticated) {
    const headers = { 'content-type': 'application/json' }
    if (authenticated) {
      if (token === null) throw new Error('房间连接已断开')
      headers.authorization = `Bearer ${token}`
    }
    const response = await fetch(new URL(path, base), {
      method: 'POST', headers, body: JSON.stringify(body), redirect: 'error',
      signal: AbortSignal.timeout(20_000),
    })
    let payload
    try { payload = await response.json() } catch { payload = null }
    if (payload === null || typeof payload !== 'object') throw new Error('房间服务返回了无法识别的内容')
    return { status: response.status, body: payload }
  }

  /**
   * 能力探测：新服务端返回 features；老服务端 404/405 或网络异常时返回 null。
   * 探测失败不阻塞加入，只是不发 identity（老服务端会拒绝未知字段）。
   * @returns {Promise<{protocol:number,features:string[]}|null>}
   */
  function capabilities() {
    if (capabilityProbe !== null) return capabilityProbe
    capabilityProbe = (async () => {
      try {
        const response = await fetch(new URL('/v1/room/capabilities', base), {
          method: 'GET', redirect: 'error', signal: AbortSignal.timeout(3_000),
          headers: { accept: 'application/json' },
        })
        if (response.status !== 200) return null
        let payload
        try { payload = await response.json() } catch { return null }
        if (payload === null || typeof payload !== 'object' || payload.ok !== true) return null
        const protocol = Number.isSafeInteger(payload.protocol) ? payload.protocol : 0
        const features = Array.isArray(payload.features)
          ? payload.features.filter(/** @param {unknown} item */ item => typeof item === 'string' && item.length <= 32)
          : []
        identitySupported = features.includes('identity')
        return { protocol, features }
      } catch {
        return null
      }
    })()
    return capabilityProbe
  }

  /** @returns {Promise<any>} */
  async function join() {
    const detected = softIdentity === null ? null : await capabilities()
    const sendIdentity = softIdentity !== null && detected !== null && identitySupported
    return serialize(async () => {
      if (token !== null) throw new Error('已经在这个房间里')
      /** @type {Record<string, any>} */
      const body = { clientId, code: roomCode, profile: self }
      if (sendIdentity) body.identity = softIdentity
      const result = await request('/v1/room/join', body, false)
      if (result.status !== 200 || result.body.ok !== true || typeof result.body.token !== 'string') {
        throw new Error(typeof result.body.reason === 'string' ? result.body.reason : '加入房间失败')
      }
      token = result.body.token
      playerId = typeof result.body.playerId === 'string' ? result.body.playerId : null
      version = Number.isSafeInteger(result.body.version) ? result.body.version : 1
      return result.body
    })
  }

  /** 长轮询：版本没变就等到服务端变化或 15 秒超时。 */
  function wait(since = version) {
    return request('/v1/room/state', { since }, true).then(result => {
      if (result.status === 200 && result.body.ok === true && Number.isSafeInteger(result.body.version)) version = result.body.version
      return result
    })
  }

  /** @param {{x?:number,y?:number,facing?:number,emote?:string,targetId?:string}} [options] */
  function update({ x, y, facing, emote = '', targetId = '' } = {}) {
    return serialize(async () => {
      rev += 1
      const result = await request('/v1/room/update', {
        rev,
        x: Number(x),
        y: Number(y),
        facing: Number(facing) < 0 ? -1 : 1,
        emote: typeof emote === 'string' ? emote : '',
        targetId: typeof targetId === 'string' ? targetId : '',
      }, true)
      if (result.status === 200 && Number.isSafeInteger(result.body.version)) version = result.body.version
      return result
    })
  }

  function care({ targetId, itemKey, op, nonce }) {
    return serialize(async () => {
      const result = await request('/v1/room/care', {
        targetId: String(targetId), itemKey: String(itemKey), op: String(op), nonce: String(nonce),
      }, true)
      if (result.status === 200 && Number.isSafeInteger(result.body.version)) version = result.body.version
      return result
    })
  }

  function careResult({ targetId, nonce, ok, reason = '', care = null }) {
    return serialize(async () => {
      const result = await request('/v1/room/care-result', {
        targetId: String(targetId), nonce: String(nonce), ok: ok === true, reason: String(reason), care,
      }, true)
      if (result.status === 200 && Number.isSafeInteger(result.body.version)) version = result.body.version
      return result
    })
  }

  function game({ seq, ext, op, data = {} }) {
    return serialize(async () => {
      const result = await request('/v1/room/game', {
        seq: Number(seq), ext: String(ext), op: String(op), data,
      }, true)
      if (result.status === 200 && Number.isSafeInteger(result.body.version)) version = result.body.version
      return result
    })
  }

  function leave() {
    return serialize(async () => {
      if (token === null) return { status: 200, body: { ok: true } }
      const result = await request('/v1/room/leave', {}, true)
      token = null
      playerId = null
      return result
    })
  }

  return Object.freeze({
    clientId,
    get playerId() { return playerId },
    get version() { return version },
    get identitySupported() { return identitySupported },
    capabilities,
    join,
    wait,
    update,
    care,
    careResult,
    game,
    leave,
    close: () => leave().catch(() => ({ status: 0, body: { ok: false } })),
  })
}
