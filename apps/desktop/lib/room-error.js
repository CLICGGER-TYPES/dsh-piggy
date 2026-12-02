// @ts-check
/**
 * 联机错误文案：服务端 reason 只用于本地判断和日志，界面只给玩家能行动的提示。
 * 未知原因不直接展示，避免泄露内部实现/名单匹配细节。
 */

const TEXT = Object.freeze({
  'banned-ip': '你所在的网络被房主封禁了',
  'banned-machine': '这台设备被房主封禁了',
  'banned-player': '你已被房主封禁',
  'banned-pig': '这只小猪被房主封禁了',
  'banned-install': '这个客户端被房主封禁了',
  banned: '你已被房主封禁',
  'not-whitelisted': '你不在这个房间的白名单里，请联系房主；可以把你的机器码发给房主',
  'identity-required': '服务器要求新版客户端身份，请升级客户端后再试',
  'identity-invalid': '身份校验没有通过，请重试或升级客户端',
  kicked: '你已被房主移出房间',
  'room-full': '房间已满，稍后再试',
  'server-full': '房间已满，稍后再试',
  'join-rate-limited': '尝试太频繁了，请等一会儿再试',
  'rate-limited': '尝试太频繁了，请等一会儿再试',
  'too-many-requests': '尝试太频繁了，请等一会儿再试',
  'version-too-old': '客户端版本太旧，请升级后再连接这个房间',
  'client-too-old': '客户端版本太旧，请升级后再连接这个房间',
  maintenance: '房间正在维护，暂时不能加入',
  'room-code-invalid': '房间码不对，检查一下再试',
  'client-already-joined': '这个客户端已经在房间里了',
  'client-id-invalid': '客户端标识无效，请重启客户端后再试',
  'join-shape-invalid': '服务器不认这次加入请求，请升级客户端',
  forbidden: '服务器拒绝了请求，检查服务器地址是否正确',
  'room-closed': '房主关闭了房间',
  'host-left': '房主关闭了房间',
  'connection-lost': '和房间断开了',
  'session-expired': '连接超时了，请重新加入',
  'json-required': '服务器返回了异常响应，检查地址是否指向房间服务器',
  'invalid-json': '服务器返回了无法识别的内容，检查地址是否指向房间服务器',
  'body-too-large': '请求太大，服务器拒绝了',
  'not-found': '这个地址不是房间服务器，检查地址和端口',
  'server-error': '房间服务器出错了，稍后再试',
})

const NETWORK = /fetch failed|ECONNREFUSED|ECONNRESET|ENOTFOUND|EAI_AGAIN|ETIMEDOUT|timeout|aborted|network|socket hang up|TLS|certificate/iu

/**
 * @param {unknown} code
 * @param {string} [fallback]
 */
export function roomErrorText(code, fallback = '操作失败，请稍后再试') {
  if (typeof code !== 'string' || code === '') return fallback
  const known = TEXT[/** @type {keyof typeof TEXT} */ (code)]
  if (typeof known === 'string') return known
  if (NETWORK.test(code)) return '连不上服务器，检查地址、端口和网络后再试'
  return fallback
}

/**
 * join/host 失败统一返回：给玩家看的 reason + 供程序判断的 code。
 * @param {unknown} code
 * @param {string} [fallback]
 */
export function roomFailure(code, fallback = '加入房间失败，请稍后再试') {
  return {
    ok: false,
    reason: roomErrorText(code, fallback),
    code: typeof code === 'string' ? code : '',
  }
}

/** 长轮询关闭原因：把服务端的 kicked/banned 等转成界面文案。 */
export function roomClosedText(code) {
  if (code === 'kicked') return TEXT.kicked
  if (code === 'banned' || (typeof code === 'string' && code.startsWith('banned-'))) return TEXT.banned
  if (code === 'room-closed' || code === 'host-left') return TEXT['room-closed']
  if (code === 'connection-lost') return TEXT['connection-lost']
  return roomErrorText(code, '和房间断开了')
}
