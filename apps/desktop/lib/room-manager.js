// @ts-check
/**
 * 房间生命周期：建房/加入、后台长轮询、节流上报自己的位置、关房与离开。
 * 房间只中继外观和位置；玩家的存档不离开本机。
 */
import { networkInterfaces as systemNetworkInterfaces } from 'node:os'

import { ownerNetworkAddressKind } from './owner-network-addresses.js'
import { preferredLanAddress } from './room-lan-address.js'
import { generateRoomCode, normalizeRoomCode } from './room-code.js'
import { createRoomClient } from './room-client.js'
import { roomErrorText } from './room-error.js'
import { startRoomDiscovery } from './room-discovery.js'
import { startRoomServer } from './room-server.js'
import {
  formatInvite, normalizeEmote, normalizeIdentity, normalizePosition, normalizeProfile,
  parseJoinFields, parseRoomInput,
} from './room-protocol.js'
import { isIpv4, parseRoomPublicUrl } from './room-public-url.js'

const MOVE_INTERVAL_MS = 50
const DEFAULT_PUBLIC_PORT = 47824

function messageOf(error, fallback) {
  return error instanceof Error && error.message !== '' ? error.message : fallback
}

/**
 * 服务端 reason -> 玩家文案；中文解析错误原样保留，其他未知原因回退。
 * code 留在结果里供测试/日志，不直接给界面。
 * @param {unknown} code
 * @param {string} fallback
 */
function failureOf(code, fallback) {
  const raw = typeof code === 'string' ? code : ''
  const mapped = roomErrorText(raw, '')
  if (mapped !== '') return { ok: false, reason: mapped, code: raw }
  if (/[\u4e00-\u9fff]/u.test(raw)) return { ok: false, reason: raw, code: '' }
  return { ok: false, reason: fallback, code: raw }
}

function delay(ms) {
  return new Promise(resolve => { const timer = setTimeout(resolve, ms); timer.unref?.() })
}

/**
 * @param {{
 *   log?: (...parts:any[])=>void,
 *   networkInterfaces?: ()=>any,
 *   onUpdate?: (snapshot:any)=>void,
 *   onClosed?: (event:{reason:string,code?:string})=>void,
 *   startServer?: typeof startRoomServer,
 *   startDiscovery?: typeof startRoomDiscovery,
 *   findHost?: (code:string)=>Promise<{address:string,port:number}|null>,
 *   createClient?: typeof createRoomClient,
 * }} [deps]
 */
export function createRoomManager(deps = {}) {
  const log = deps.log ?? (() => {})
  const onUpdate = deps.onUpdate ?? (() => {})
  const onClosed = deps.onClosed ?? (() => {})
  const startServer = deps.startServer ?? startRoomServer
  const startDiscovery = deps.startDiscovery ?? startRoomDiscovery
  const createClient = deps.createClient ?? createRoomClient
  const findHost = deps.findHost ?? (async code => {
    const { findRoomHost } = await import('./room-discovery.js')
    return findRoomHost(code, { interfaces: deps.networkInterfaces })
  })

  /** @type {any} */
  let session = null
  /** @type {any} */
  let snapshot = null

  function publish(body) {
    if (session === null) return
    snapshot = {
      ok: true,
      inRoom: true,
      hosting: session.role === 'host',
      code: session.code,
      selfId: session.selfId,
      version: body.version,
      room: body.room,
      caps: Array.isArray(body.room?.caps) ? body.room.caps : [],
      features: Array.isArray(body.room?.features) ? body.room.features : [],
      protocol: Number.isSafeInteger(body.room?.protocol) ? body.room.protocol : null,
      authority: typeof body.room?.authority === 'string' ? body.room.authority : '',
      players: body.players,
      careEvents: body.careEvents ?? [],
      careResults: body.careResults ?? [],
      gameEvents: Array.isArray(body.gameEvents) ? body.gameEvents : [],
      endpoint: { address: session.address, port: session.port, protocol: session.protocol ?? 'http' },
      publicUrl: session.publicUrl ?? '',
      invite: session.invite ?? '',
      webInvite: session.webInvite ?? '',
      localPort: session.localPort ?? 0,
    }
    onUpdate(snapshot)
  }

  function clearTimers(current) {
    if (current.moveTimer !== null) { clearTimeout(current.moveTimer); current.moveTimer = null }
    if (current.moveBusy === true) current.moveBusy = false
  }

  function publishClosed(reason, code = '') {
    snapshot = null
    onClosed({ reason, code })
  }

  async function pollLoop(current, initialVersion) {
    let since = initialVersion
    let failures = 0
    while (!current.stopped) {
      let result
      try {
        result = await current.client.wait(since)
      } catch (error) {
        if (current.stopped) return
        failures += 1
        if (failures >= 3) {
          await endWith(current, 'connection-lost')
          return
        }
        log('room poll retry', messageOf(error, 'unreachable'))
        await delay(400)
        continue
      }
      if (current.stopped) return
      if (result.status === 200 && result.body?.ok === true) {
        failures = 0
        since = result.body.version
        current.version = result.body.version
        publish(result.body)
        continue
      }
      const reason = typeof result.body?.reason === 'string' ? result.body.reason : ''
      if (reason === 'kicked') {
        await endWith(current, 'kicked', 'kicked')
        return
      }
      if (reason === 'banned' || reason.startsWith('banned-')) {
        await endWith(current, 'banned', reason)
        return
      }
      if (result.status === 401 && (reason === 'unauthorized' || reason === 'session-expired')) {
        await endWith(current, 'session-expired', reason)
        return
      }
      if (reason === 'room-closed' || reason === 'host-left' || result.status === 410) {
        await endWith(current, 'room-closed', reason)
        return
      }
      failures += 1
      if (failures >= 3) {
        await endWith(current, 'connection-lost')
        return
      }
      await delay(400)
    }
  }

  /** 对端已关房或网络断开：不再向服务端发离开请求。 */
  async function endWith(current, reason, code = '') {
    if (current.stopped && session !== current) return
    current.stopped = true
    clearTimers(current)
    if (session === current) session = null
    current.discovery?.close()
    if (current.server !== null) { try { await current.server.close(reason) } catch { /* 已关闭 */ } }
    void current.client.close()
    publishClosed(reason, code)
  }

  function startLoop(current, body) {
    publish(body)
    void pollLoop(current, body.version)
  }

  function startMoves(current) {
    if (current.moveTimer !== null) return
    current.moveTimer = setTimeout(async () => {
      current.moveTimer = null
      if (current.stopped) return
      if (current.pendingMove !== null && current.moveBusy !== true) {
        const pending = current.pendingMove
        current.pendingMove = null
        current.moveBusy = true
        try { await current.client.update({ x: pending.x, y: pending.y, facing: pending.facing }) }
        catch { /* 下一次移动会补上最新位置 */ }
        current.moveBusy = false
      }
      if (current.pendingMove !== null) startMoves(current)
    }, MOVE_INTERVAL_MS)
    current.moveTimer.unref?.()
  }

  async function host(profile, options = {}) {
    if (session !== null) return { ok: false, reason: '已经在房间里了' }
    let normalized
    try { normalized = normalizeProfile(profile) } catch (error) { return { ok: false, reason: messageOf(error, '小猪资料不完整') } }
    const identity = normalizeIdentity(options.identity)
    const publicUrl = options.publicUrl === undefined || options.publicUrl === ''
      ? null
      : parseRoomPublicUrl(options.publicUrl)
    if (options.publicUrl !== undefined && options.publicUrl !== '' && publicUrl === null) {
      return { ok: false, reason: '公网地址格式不对：填 https://域名 或 http://公网IP:端口，不要带路径' }
    }
    let listenAddress = ''
    let listenPort = 0
    let advertisedHost = ''
    let advertisedPort = null
    let allowPublic = false
    let trustProxy = false
    if (publicUrl === null) {
      const lan = preferredLanAddress((deps.networkInterfaces ?? systemNetworkInterfaces)())
      if (lan === null) return { ok: false, reason: '没有找到可用的局域网地址，请先连上 Wi-Fi 或网线；公网服务器请填写对外地址' }
      listenAddress = lan.address
      advertisedHost = lan.address
    } else {
      const kind = ownerNetworkAddressKind(publicUrl.host)
      advertisedHost = publicUrl.host
      advertisedPort = publicUrl.port
      if (kind === 'private' || kind === 'loopback' || kind === 'link-local') {
        listenAddress = publicUrl.host
        listenPort = publicUrl.port
      } else if (isIpv4(publicUrl.host) && publicUrl.protocol === 'http') {
        // 公网 IPv4 直连：监听所有网卡；用户自行处理防火墙、端口和访问控制。
        listenAddress = '0.0.0.0'
        listenPort = Number.isSafeInteger(options.port) && options.port > 0 ? options.port : publicUrl.port
        allowPublic = true
      } else {
        // 域名或 HTTPS 公网 IP 默认走 TLS 反向代理：本机监听回环，代理转到这个固定端口。
        listenAddress = '127.0.0.1'
        listenPort = Number.isSafeInteger(options.port) && options.port > 0 ? options.port : DEFAULT_PUBLIC_PORT
        allowPublic = true
        trustProxy = true
      }
    }
    const code = generateRoomCode()
    /** @type {any} */
    let server = null
    /** @type {any} */
    let discovery = null
    /** @type {any} */
    let client = null
    try {
      server = await startServer({
        code, listenAddress, port: listenPort,
        advertisedHost, advertisedPort, allowPublic, trustProxy, log,
      })
      const port = server.status().port
      const localAddress = listenAddress === '0.0.0.0' ? '127.0.0.1' : listenAddress
      if (publicUrl === null) {
        discovery = await startDiscovery({ code, httpPort: port, advertisedHost: localAddress })
      }
      client = createClient({ baseUrl: `http://${localAddress}:${port}`, code, profile: normalized, identity })
      const joined = await client.join()
      const inviteProtocol = publicUrl !== null && publicUrl.protocol === 'https' ? 'https' : 'http'
      const inviteAddress = publicUrl === null ? advertisedHost : publicUrl.host
      const invitePort = publicUrl === null ? port : (advertisedPort ?? publicUrl.port ?? port)
      const invite = formatInvite({ protocol: inviteProtocol, address: inviteAddress, port: invitePort, code })
      session = {
        role: 'host', code, server, discovery, client,
        selfId: joined.playerId, version: joined.version, address: localAddress, port,
        protocol: publicUrl === null ? 'http' : publicUrl.protocol,
        localPort: port, publicUrl: publicUrl?.origin ?? '',
        invite,
        webInvite: publicUrl === null ? '' : `${publicUrl.origin}/#PIG-${code}`,
        stopped: false, moveTimer: null, moveBusy: false, pendingMove: null,
      }
      startLoop(session, joined)
      log('room hosted', code, localAddress + ':' + port, publicUrl?.origin ?? 'lan')
      return { ok: true, ...snapshot }
    } catch (error) {
      try { await client?.close() } catch { /* 未加入 */ }
      discovery?.close()
      if (server !== null) { try { await server.close('failed') } catch { /* 未启动 */ } }
      const raw = messageOf(error, '创建房间失败')
      log('room host failed', raw)
      if (/EADDRINUSE|address already in use/i.test(raw)) {
        return { ok: false, reason: '本机已经有联机房间在运行，或联机端口被占用', code: 'EADDRINUSE' }
      }
      return failureOf(raw, '创建房间失败，检查网络和端口后再试')
    }
  }

  async function join(input, profile, options = {}) {
    if (session !== null) return { ok: false, reason: '已经在房间里了' }
    const parsed = input !== null && typeof input === 'object' && !Array.isArray(input)
      ? parseJoinFields(input.address, input.code)
      : parseRoomInput(input)
    if (parsed.ok !== true) return { ok: false, reason: parsed.reason }
    let normalized
    try { normalized = normalizeProfile(profile) } catch (error) { return { ok: false, reason: messageOf(error, '小猪资料不完整') } }
    const identity = normalizeIdentity(options.identity)
    let endpoint
    if (typeof parsed.address === 'string') {
      endpoint = { address: parsed.address, port: parsed.port }
    } else {
      endpoint = await findHost(parsed.code)
      if (endpoint === null) return { ok: false, reason: '没有找到这个房间，确认在同一 Wi-Fi 下，或粘贴完整邀请串' }
    }
    const protocol = parsed.protocol ?? 'http'
    const code = normalizeRoomCode(parsed.code) ?? parsed.code
    const client = createClient({
      baseUrl: `${protocol}://${endpoint.address}:${endpoint.port}`,
      code: parsed.code, profile: normalized, identity,
    })
    try {
      const joined = await client.join()
      const webPort = protocol === 'https' && endpoint.port === 443 ? '' : ':' + endpoint.port
      session = {
        role: 'guest', code, server: null, discovery: null, client,
        selfId: joined.playerId, version: joined.version, address: endpoint.address, port: endpoint.port,
        protocol,
        invite: formatInvite({ protocol, address: endpoint.address, port: endpoint.port, code }),
        webInvite: `${protocol}://${endpoint.address}${webPort}/#PIG-${code}`,
        stopped: false, moveTimer: null, moveBusy: false, pendingMove: null,
      }
      startLoop(session, joined)
      log('room joined', parsed.code, endpoint.address + ':' + endpoint.port)
      return { ok: true, ...snapshot }
    } catch (error) {
      try { await client.close() } catch { /* 未加入 */ }
      const raw = messageOf(error, '加入房间失败')
      log('room join failed', raw)
      return failureOf(raw, '加入房间失败，检查地址、房间码和网络后再试')
    }
  }

  function move(x, y, facing) {
    const current = session
    if (current === null || current.stopped) return { ok: false, reason: '不在房间里' }
    let position
    try { position = normalizePosition(x, y, facing) } catch (error) { return { ok: false, reason: messageOf(error, '位置无效') } }
    current.pendingMove = position
    startMoves(current)
    return { ok: true }
  }

  async function emote(name, targetId, x, y, facing) {
    const current = session
    if (current === null || current.stopped) return { ok: false, reason: '不在房间里' }
    const emote = normalizeEmote(name)
    if (emote === '') return { ok: false, reason: '表情无效' }
    let position
    try { position = normalizePosition(x, y, facing) } catch (error) { return { ok: false, reason: messageOf(error, '位置无效') } }
    try {
      const result = await current.client.update({
        x: position.x, y: position.y, facing: position.facing, emote,
        targetId: typeof targetId === 'string' ? targetId : '',
      })
      if (result.status !== 200 || result.body?.ok !== true) return { ok: false, reason: typeof result.body?.reason === 'string' ? result.body.reason : '表情没发出去' }
      return { ok: true }
    } catch (error) {
      return { ok: false, reason: messageOf(error, '表情没发出去') }
    }
  }

  async function care({ targetId, itemKey, op, nonce }) {
    const current = session
    if (current === null || current.stopped) return { ok: false, reason: '不在房间里' }
    try {
      const result = await current.client.care({ targetId, itemKey, op, nonce })
      if (result.status !== 200 || result.body?.ok !== true) {
        return { ok: false, reason: typeof result.body?.reason === 'string' ? result.body.reason : '照顾没发出去' }
      }
      return { ok: true }
    } catch (error) {
      return { ok: false, reason: messageOf(error, '照顾没发出去') }
    }
  }

  async function careResult({ targetId, nonce, ok, reason = '', care = null }) {
    const current = session
    if (current === null || current.stopped) return { ok: false, reason: '不在房间里' }
    try {
      const result = await current.client.careResult({ targetId, nonce, ok, reason, care })
      if (result.status !== 200 || result.body?.ok !== true) {
        return { ok: false, reason: typeof result.body?.reason === 'string' ? result.body.reason : '照顾结果没发出去' }
      }
      return { ok: true }
    } catch (error) {
      return { ok: false, reason: messageOf(error, '照顾结果没发出去') }
    }
  }

  /** 扩展的游戏消息：只转发，不解析；格式和大小由房间服务端校验。 */
  async function game(input) {
    const current = session
    if (current === null || current.stopped) return { ok: false, reason: '不在房间里' }
    if (typeof current.client.game !== 'function') return { ok: false, reason: '这版联机不支持游戏通道' }
    try {
      const result = await current.client.game({
        seq: input?.seq, ext: input?.ext, op: input?.op,
        data: input?.data !== null && typeof input?.data === 'object' && !Array.isArray(input.data) ? input.data : {},
      })
      if (result.status !== 200 || result.body?.ok !== true) {
        return { ok: false, reason: typeof result.body?.reason === 'string' ? result.body.reason : '游戏消息没发出去' }
      }
      if (Number.isSafeInteger(result.body.version)) current.version = result.body.version
      return {
        ok: true,
        duplicate: result.body.duplicate === true,
        version: result.body.version,
        eventId: Number.isSafeInteger(result.body.eventId) ? result.body.eventId : null,
      }
    } catch (error) {
      return { ok: false, reason: messageOf(error, '游戏消息没发出去') }
    }
  }

  async function leave(reason = 'left') {
    const current = session
    if (current === null) return { ok: true }
    session = null
    current.stopped = true
    clearTimers(current)
    if (current.role === 'host') {
      try { await current.client.leave() } catch { /* 房间已经在关 */ }
      try { await current.server.close('host-left') } catch { /* 已关闭 */ }
      current.discovery?.close()
    } else {
      try { await current.client.leave() } catch { /* 对端已断开 */ }
    }
    publishClosed(reason)
    return { ok: true }
  }

  function status() {
    if (snapshot === null) return { ok: true, inRoom: false, desktop: true }
    return { ...snapshot, ok: true }
  }

  return Object.freeze({
    host,
    join,
    move,
    emote,
    care,
    careResult,
    game,
    leave,
    status,
    dispose: () => leave('quit'),
  })
}
