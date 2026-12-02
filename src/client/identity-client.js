// @ts-check
/**
 * 客户端本地身份：持久 installId + 由它派生的短机器码。
 *
 * 机器码只用于软白名单/软封禁的展示与匹配，客户端可以重装/伪造，
 * 不是账号，也不是安全凭证。pigId 来自当前面板/存档上下文，有就带，
 * 没有也不阻塞加入。
 */

const INSTALL_ID_KEY = 'dsh-piggy.room.installId.v1'
const RECENT_KEY = 'dsh-piggy.room.recents.v1'
const INSTALL_ID = /^[A-Za-z0-9][A-Za-z0-9._:-]{7,79}$/u
const PIG_ID = /^[A-Za-z0-9][A-Za-z0-9._:-]{0,127}$/u
const MACHINE_CODE_ALPHABET = '23456789ABCDEFGHJKLMNPQRSTUVWXYZ'
const MASK64 = 0xffffffffffffffffn
let memoryInstallId = ''

/** @param {unknown} value */
export function isValidInstallId(value) {
  return typeof value === 'string' && INSTALL_ID.test(value)
}

/** @param {unknown} value */
export function isValidMachineCode(value) {
  return typeof value === 'string' && /^MC-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}$/u.test(value)
}

function randomHex(byteLength) {
  const bytes = new Uint8Array(byteLength)
  const crypto = globalThis.crypto
  if (crypto !== null && crypto !== undefined && typeof crypto.getRandomValues === 'function') {
    crypto.getRandomValues(bytes)
  } else {
    for (let index = 0; index < bytes.length; index += 1) bytes[index] = Math.floor(Math.random() * 256)
  }
  return [...bytes].map(byte => byte.toString(16).padStart(2, '0')).join('')
}

function newInstallId(randomUUID) {
  try {
    if (typeof randomUUID === 'function') {
      const value = randomUUID()
      if (isValidInstallId(value)) return value
    }
    if (globalThis.crypto !== null && globalThis.crypto !== undefined && typeof globalThis.crypto.randomUUID === 'function') {
      const value = globalThis.crypto.randomUUID()
      if (isValidInstallId(value)) return value
    }
  } catch { /* 回退到随机 hex */ }
  return randomHex(16)
}

function hash64(text) {
  let hash = 0xcbf29ce484222325n
  for (const character of text) {
    const code = character.codePointAt(0) ?? 0
    hash ^= BigInt(code)
    hash = (hash * 0x100000001b3n) & MASK64
  }
  hash ^= hash >> 33n
  hash = (hash * 0xff51afd7ed558ccdn) & MASK64
  hash ^= hash >> 33n
  return hash
}

/**
 * 稳定短码 `MC-XXXX-XXXX-XXXX`，同一 installId 永远得到同一码。
 * 只做展示/软匹配；不要把它当不可伪造的设备指纹。
 * @param {unknown} installId
 */
export function machineCodeFromInstallId(installId) {
  if (!isValidInstallId(installId)) return ''
  let value = hash64(installId) & 0xfffffffffffffffn
  let out = ''
  for (let index = 0; index < 12; index += 1) {
    out = MACHINE_CODE_ALPHABET[Number(value & 31n)] + out
    value >>= 5n
  }
  return 'MC-' + out.slice(0, 4) + '-' + out.slice(4, 8) + '-' + out.slice(8, 12)
}

function storageOf(win) {
  try {
    const storage = win?.localStorage
    if (storage !== null && storage !== undefined &&
        typeof storage.getItem === 'function' && typeof storage.setItem === 'function') return storage
  } catch { /* 隐私模式/权限拒绝 */ }
  return null
}

function readItem(storage, key) {
  if (storage === null) return ''
  try {
    const value = storage.getItem(key)
    return typeof value === 'string' ? value : ''
  } catch {
    return ''
  }
}

function writeItem(storage, key, value) {
  if (storage === null) return
  try { storage.setItem(key, value) } catch { /* 存不下就只在本次运行使用 */ }
}

/**
 * @param {{window?:any,storage?:any,randomUUID?:()=>string}} [options]
 * @returns {{v:1,installId:string,machineCode:string,pigId:string}}
 */
export function loadRoomIdentity(options = {}) {
  const win = options.window ?? (typeof window !== 'undefined' ? window : null)
  const storage = options.storage ?? storageOf(win)
  let installId = readItem(storage, INSTALL_ID_KEY)
  if (!isValidInstallId(installId)) {
    installId = memoryInstallId
    if (!isValidInstallId(installId)) {
      installId = newInstallId(options.randomUUID)
      memoryInstallId = installId
    }
    writeItem(storage, INSTALL_ID_KEY, installId)
  } else {
    memoryInstallId = installId
  }
  return {
    v: 1,
    installId,
    machineCode: machineCodeFromInstallId(installId),
    pigId: readPigId(win),
  }
}

/**
 * 当前小猪 ID：宠物窗口从 preload 拿，面板从 `?pig=` 拿。
 * 都没有就返回空，join 仍然继续。
 * @param {any} [win]
 */
export function readPigId(win = typeof window !== 'undefined' ? window : null) {
  const fromShell = win?.piggyShell?.pigId
  if (typeof fromShell === 'string' && PIG_ID.test(fromShell)) return fromShell
  try {
    const search = win?.location?.search
    if (typeof search === 'string' && search !== '') {
      const value = new URLSearchParams(search).get('pig')
      if (typeof value === 'string' && PIG_ID.test(value)) return value
    }
  } catch { /* 没有 location 或不是合法 URL */ }
  return ''
}

/**
 * 最近服务器：成功加入后记录 protocol/address/port，最多 5 条。
 * @param {{window?:any,storage?:any}} [options]
 * @returns {Array<{protocol:'http'|'https',address:string,port:number,at:number}>}
 */
export function readRecentServers(options = {}) {
  const win = options.window ?? (typeof window !== 'undefined' ? window : null)
  const storage = options.storage ?? storageOf(win)
  const raw = readItem(storage, RECENT_KEY)
  if (raw === '') return []
  try {
    const parsed = JSON.parse(raw)
    if (!Array.isArray(parsed)) return []
    /** @type {Array<{protocol:'http'|'https',address:string,port:number,at:number}>} */
    const out = []
    for (const item of parsed) {
      if (item === null || typeof item !== 'object') continue
      const protocol = item.protocol === 'https' ? 'https' : 'http'
      const address = typeof item.address === 'string' ? item.address.slice(0, 253).toLowerCase() : ''
      const port = Number(item.port)
      const at = Number(item.at)
      if (address === '' || !Number.isSafeInteger(port) || port < 1 || port > 65535) continue
      out.push({ protocol, address, port, at: Number.isFinite(at) ? at : 0 })
    }
    return out.slice(0, 5)
  } catch {
    return []
  }
}

/**
 * @param {{protocol?:unknown,address?:unknown,port?:unknown}} endpoint
 * @param {{window?:any,storage?:any,now?:number}} [options]
 */
export function rememberRecentServer(endpoint, options = {}) {
  /** @type {'http'|'https'} */
  const protocol = endpoint?.protocol === 'https' ? 'https' : 'http'
  const address = typeof endpoint?.address === 'string' ? endpoint.address.trim().toLowerCase().slice(0, 253) : ''
  const port = Number(endpoint?.port)
  if (address === '' || !Number.isSafeInteger(port) || port < 1 || port > 65535) return []
  const win = options.window ?? (typeof window !== 'undefined' ? window : null)
  const storage = options.storage ?? storageOf(win)
  const current = readRecentServers({ window: win, storage })
    .filter(item => !(item.address === address && item.port === port && item.protocol === protocol))
  /** @type {Array<{protocol:'http'|'https',address:string,port:number,at:number}>} */
  const next = [{ protocol, address, port, at: Number(options.now) || Date.now() }, ...current].slice(0, 5)
  writeItem(storage, RECENT_KEY, JSON.stringify(next))
  return next
}

/** @param {{protocol?:string,address:string,port:number}} endpoint */
export function recentServerLabel(endpoint) {
  return (endpoint.protocol === 'https' ? 'https://' : '') + endpoint.address + ':' + endpoint.port
}
