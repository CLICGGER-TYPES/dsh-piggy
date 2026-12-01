// @ts-check
/**
 * 面板里的好友联机只读房间：大窗口有 app.room 完整游戏通道；
 * 面板没有，但 preload 仍暴露 window.piggyShell.room 的状态/邀请能力。
 * 这里只读，不发游戏消息；真正开局由「进入联机牌桌」打开大窗口。
 */

function isObject(value) {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
}

export function roomChannel(app) {
  if (app && isObject(app.room)) return app.room
  const host = typeof window !== 'undefined' ? /** @type {any} */ (window) : null
  const room = host && isObject(host.piggyShell) && isObject(host.piggyShell.room) ? host.piggyShell.room : null
  if (room === null || typeof room.status !== 'function') return null
  const readOnly = {
    readOnly: true,
    status: () => room.status(),
    onUpdate: callback => { if (typeof room.onUpdate === 'function') room.onUpdate(callback) },
    onClosed: callback => { if (typeof room.onClosed === 'function') room.onClosed(callback) },
    copy: () => typeof room.copy === 'function' ? room.copy() : Promise.resolve({ ok: false }),
  }
  return readOnly
}
