// @ts-check
/**
 * 主屏「联机」：大厅（创建/加入）和房间状态。真正的草地场景在独立房间窗口里，
 * 面板只做入口和状态，避免把 368px 的面板撑成大厅。
 * @module dsh-piggy/client/tabs/room
 */
import { artSource } from '../art-path.js'
import { button, el } from '../dom.js'
import {
  loadRoomIdentity, readRecentServers, recentServerLabel, rememberRecentServer,
} from '../identity-client.js'
import { roomBridge } from '../room-bridge.js'
import { roomClosedText, roomErrorText } from '../room-error.js'

/** @type {any} */
let cached = null
let fetchedAt = 0
let loading = false
let generation = 0
/** @type {any} */
let activeUi = null
let joinMode = false
let focusJoin = false
let joinAddress = ''
let joinCode = ''
let publicMode = false
let publicUrl = ''
let focusPublic = false
let busy = false
let notice = ''
let subscribed = false

function signature(value) {
  if (value === null || typeof value !== 'object') return ''
  const players = Array.isArray(value.players)
    ? value.players.map(player => [player.id, player.name, player.level, player.x, player.host,
      player.care?.satiety, player.care?.cleanliness, player.care?.happiness].join(':')).join(',')
    : ''
  return [value.inRoom, value.hosting, value.code, value.selfId, players].join('|')
}

function subscribe(bridge) {
  if (subscribed) return
  subscribed = true
  if (typeof bridge.onUpdate === 'function') {
    bridge.onUpdate(function (snapshot) {
      generation += 1
      const before = signature(cached)
      cached = snapshot
      fetchedAt = Date.now()
      if (signature(snapshot) !== before) activeUi?.renderContent?.()
    })
  }
  if (typeof bridge.onClosed === 'function') {
    bridge.onClosed(function (detail) {
      generation += 1
      cached = { ok: true, inRoom: false }
      fetchedAt = Date.now()
      notice = closeNotice(detail)
      activeUi?.renderContent?.()
    })
  }
}

function refresh(ui, bridge) {
  subscribe(bridge)
  if (loading) return
  if (cached !== null && Date.now() - fetchedAt < 3000) return
  loading = true
  const requestGeneration = generation
  Promise.resolve(bridge.status()).then(function (status) {
    loading = false
    fetchedAt = Date.now()
    if (requestGeneration !== generation) return
    const before = signature(cached)
    if (status !== null && typeof status === 'object') cached = status
    if (signature(cached) !== before) ui.renderContent()
  }).catch(function () {
    loading = false
    fetchedAt = Date.now()
  })
}

function actionOf(ui, key) {
  const action = ui.view?.actions?.[key] ?? {}
  const wait = Number(action.waitSeconds)
  return {
    ready: action.ready !== false,
    waitSeconds: Number.isFinite(wait) ? Math.max(0, Math.min(3600, Math.round(wait))) : 0,
    blocked: action.blocked === 'away' || action.blocked === 'hungry' ? action.blocked : null,
  }
}

function profileOf(ui) {
  const pig = ui.view?.pig
  const stage = pig?.stage
  let art = ''
  try {
    const source = artSource(stage?.art)
    art = source.startsWith('/dsh-piggy/art/') ? source.slice('/dsh-piggy/art/'.length) : ''
  } catch { art = '' }
  return {
    name: typeof pig?.name === 'string' ? pig.name : '小猪',
    level: Number(pig?.level?.level) || 1,
    stage: stage?.key ?? 'piglet',
    art,
    emoji: typeof stage?.emoji === 'string' ? stage.emoji : '🐖',
    size: Number.isFinite(Number(stage?.size)) && Number(stage?.size) > 0 ? Number(stage.size) / 60 : 1,
    label: stage?.label ?? '',
    mood: typeof pig?.mood === 'string' ? pig.mood : '',
    moodLabel: typeof pig?.moodLabel === 'string' ? pig.moodLabel : '',
    care: {
      satiety: Number(pig?.satiety) || 0,
      cleanliness: Number(pig?.cleanliness) || 0,
      happiness: Number(pig?.happiness) || 0,
    },
    actions: Object.fromEntries(['feed', 'bathe', 'play', 'pet'].map(key => [key, actionOf(ui, key)])),
    status: {
      level: pig?.level ?? null,
      health: Number(pig?.health) || 0,
      healthPercent: Number(pig?.healthPercent) || 0,
      maxHealth: Number(ui.view?.maxHealth) || 5,
      traits: pig?.traits ?? null,
      weight: typeof pig?.weight === 'string' ? pig.weight : '',
      bodyWeight: pig?.bodyWeight ?? null,
      mood: typeof pig?.mood === 'string' ? pig.mood : '',
      moodLabel: typeof pig?.moodLabel === 'string' ? pig.moodLabel : '',
      illness: pig?.illness ?? null,
    },
    card: {
      birthday: typeof ui.view?.profile?.birthday === 'string' ? ui.view.profile.birthday : '',
      zodiac: ui.view?.profile?.zodiac ?? null,
      personality: ui.view?.profile?.personality ?? null,
      catchphrase: typeof ui.view?.profile?.catchphrase === 'string' ? ui.view.profile.catchphrase : '',
      motto: typeof ui.view?.profile?.motto === 'string' ? ui.view.profile.motto : '',
      counts: ui.view?.profile?.counts ?? null,
    },
  }
}

function statusLine(ui) {
  const line = el('div', 'dp-room-status')
  line.appendChild(el('i', 'dp-room-dot'))
  line.appendChild(el('span', null, '局域网 / 公网服务器 · 和好友一起玩'))
  ui.content.appendChild(line)
}

function errorLine(ui, text) {
  if (text === '') return
  const row = el('div', 'dp-room-error', text)
  ui.content.appendChild(row)
}

/** 主进程已经给中文就直接用；旧外壳/旧主进程只给 code 或英文内部信息时再映射。 */
function failureText(result, fallback) {
  const code = typeof result?.code === 'string' ? result.code : ''
  if (code !== '') return roomErrorText(code, fallback)
  const reason = typeof result?.reason === 'string' ? result.reason : ''
  if (reason === '') return fallback
  if (/[\u4e00-\u9fff]/u.test(reason)) return reason
  return roomErrorText(reason, fallback)
}

function closeNotice(detail) {
  const code = typeof detail?.code === 'string' && detail.code !== '' ? detail.code : detail?.reason
  return roomClosedText(code)
}

function copyText(bridge, text, ui) {
  const fallback = function () {
    try {
      const clipboard = typeof navigator !== 'undefined' ? navigator.clipboard : null
      if (clipboard !== null && typeof clipboard.writeText === 'function') return Promise.resolve(clipboard.writeText(text)).then(() => true)
    } catch { /* 没有权限 */ }
    return Promise.resolve(false)
  }
  const write = typeof bridge.copyText === 'function' ? Promise.resolve(bridge.copyText(text)).then(result => result?.ok === true) : fallback()
  Promise.resolve(write).then(function (ok) {
    notice = ok ? '机器码已复制' : '复制失败'
    ui.renderContent()
  }).catch(function () {
    notice = '复制失败'
    ui.renderContent()
  })
}

function identityLine(ui, bridge) {
  const identity = loadRoomIdentity()
  const card = el('div', 'dp-room-identity')
  const row = el('div', 'dp-room-identity-row')
  row.appendChild(el('span', 'dp-room-identity-label', '本机机器码'))
  row.appendChild(el('code', 'dp-room-machine-code', identity.machineCode))
  const copy = button('dp-mini dp-mini-plain dp-room-identity-copy', { 'data-room-machine-copy': 'true' }, function () {
    copyText(bridge, identity.machineCode, ui)
  })
  copy.textContent = '复制'
  row.appendChild(copy)
  card.appendChild(row)
  card.appendChild(el('p', 'dp-room-identity-hint', '只用于软白名单/软封禁，客户端可以重装或伪造，不是安全凭证。'))
  ui.content.appendChild(card)
  return identity
}

function recentServerChips(ui) {
  const recents = readRecentServers()
  if (recents.length === 0) return
  const wrap = el('div', 'dp-room-recents')
  wrap.appendChild(el('span', 'dp-room-recents-label', '最近服务器'))
  recents.forEach(function (entry) {
    const label = recentServerLabel(entry)
    const chip = button('dp-room-recent', { 'data-room-recent': label }, function () {
      joinAddress = (entry.protocol === 'https' ? 'https://' : 'http://') + entry.address + ':' + entry.port
      notice = ''
      ui.renderContent()
    })
    chip.textContent = label
    wrap.appendChild(chip)
  })
  ui.content.appendChild(wrap)
}

function renderLobby(ui, bridge) {
  const hero = el('div', 'dp-room-hero')
  const banner = /** @type {HTMLImageElement} */ (el('img', 'dp-room-hero-art'))
  banner.src = '/dsh-piggy/art/room-lobby.png'
  banner.alt = ''
  banner.draggable = false
  const fallback = el('div', 'dp-room-pigs')
  ;['a', 'b', 'c'].forEach(function (tone) {
    const wrap = el('span', 'dp-room-pig dp-room-pig-' + tone, '🐖')
    fallback.appendChild(wrap)
  })
  fallback.hidden = true
  banner.addEventListener('error', function () {
    banner.hidden = true
    fallback.hidden = false
  })
  hero.appendChild(banner)
  hero.appendChild(fallback)
  hero.appendChild(el('p', 'dp-room-intro', '联机后，朋友的猪会直接出现在你的桌面上。'))
  ui.content.appendChild(hero)

  const actions = el('div', 'dp-room-actions')
  const create = button('dp-mini dp-room-create', { 'data-room-create': 'true' }, function () {
    if (busy) return
    if (publicMode && publicUrl.trim() === '') { notice = '先填公网地址，或收起公网服务器'; ui.renderContent(); return }
    busy = true
    notice = ''
    Promise.resolve(bridge.host(profileOf(ui), {
      publicUrl: publicMode ? publicUrl.trim() : '',
      identity: loadRoomIdentity(),
    })).then(function (result) {
      busy = false
      if (result?.ok === true) {
        generation += 1
        cached = result
        fetchedAt = Date.now()
        // 创建后先留在面板：让房主先复制房间码/邀请串，准备好再手动进房间。
      } else {
        notice = failureText(result, '创建房间失败')
      }
      ui.renderContent()
    }).catch(function () {
      busy = false
      notice = '创建房间失败，检查网络和端口后再试'
      ui.renderContent()
    })
  })
  create.textContent = busy ? '正在创建…' : '创建房间'
  actions.appendChild(create)

  const joinToggle = button('dp-mini dp-mini-plain dp-room-join-toggle', { 'data-room-join-toggle': 'true' }, function () {
    joinMode = !joinMode
    focusJoin = joinMode
    notice = ''
    ui.renderContent()
  })
  joinToggle.textContent = joinMode ? '收起' : '加入房间'
  actions.appendChild(joinToggle)
  ui.content.appendChild(actions)

  const publicToggle = button('dp-room-public-toggle', { 'data-room-public-toggle': 'true' }, function () {
    publicMode = !publicMode
    focusPublic = publicMode
    notice = ''
    ui.renderContent()
  })
  publicToggle.textContent = publicMode ? '收起公网服务器' : '公网服务器（可选）'
  ui.content.appendChild(publicToggle)

  if (publicMode) {
    const form = el('div', 'dp-room-public-form')
    const label = el('label', null, '对外地址')
    const input = /** @type {HTMLInputElement} */ (el('input', 'dp-room-input'))
    input.type = 'url'
    input.maxLength = 512
    input.value = publicUrl
    input.placeholder = 'https://piggy.example.com'
    input.autocomplete = 'off'
    input.spellcheck = false
    input.setAttribute('data-room-public-input', 'true')
    input.setAttribute('aria-label', '公网地址')
    input.addEventListener('input', function () { publicUrl = input.value })
    input.addEventListener('focus', function () { focusPublic = false })
    input.addEventListener('blur', function () { publicUrl = input.value })
    form.appendChild(label)
    form.appendChild(input)
    form.appendChild(el('p', 'dp-room-public-hint', '域名默认按 HTTPS 反向代理处理，本机监听 127.0.0.1:47824；公网 IP 直连请填 http://IP:端口。填好后创建房间，会生成可粘贴的邀请串。'))
    ui.content.appendChild(form)
    if (focusPublic) {
      focusPublic = false
      setTimeout(function () { try { input.focus() } catch { /* 面板可能已经关了 */ } }, 0)
    }
  }

  if (joinMode) {
    const form = el('div', 'dp-room-join-form')
    const addressField = el('label', 'dp-room-field')
    addressField.appendChild(el('span', 'dp-room-field-label', '服务器地址'))
    const addressInput = /** @type {HTMLInputElement} */ (el('input', 'dp-room-input'))
    addressInput.type = 'text'
    addressInput.maxLength = 512
    addressInput.value = joinAddress
    addressInput.placeholder = '192.168.1.20:47824 或 https://piggy.example.com'
    addressInput.autocomplete = 'off'
    addressInput.spellcheck = false
    addressInput.setAttribute('data-room-server-input', 'true')
    addressInput.setAttribute('data-room-input', 'true')
    addressInput.setAttribute('aria-label', '服务器地址')
    addressInput.addEventListener('input', function () { joinAddress = addressInput.value })
    addressInput.addEventListener('blur', function () { joinAddress = addressInput.value })
    addressField.appendChild(addressInput)
    form.appendChild(addressField)

    const codeField = el('label', 'dp-room-field')
    codeField.appendChild(el('span', 'dp-room-field-label', '房间码'))
    const codeInput = /** @type {HTMLInputElement} */ (el('input', 'dp-room-input dp-room-code-input'))
    codeInput.type = 'text'
    codeInput.maxLength = 512
    codeInput.value = joinCode
    codeInput.placeholder = 'PIG-7K2M'
    codeInput.autocomplete = 'off'
    codeInput.spellcheck = false
    codeInput.setAttribute('data-room-code-input', 'true')
    codeInput.setAttribute('data-room-input', 'true')
    codeInput.setAttribute('aria-label', '房间码')
    codeInput.addEventListener('input', function () { joinCode = codeInput.value })
    codeInput.addEventListener('blur', function () { joinCode = codeInput.value })
    codeField.appendChild(codeInput)
    form.appendChild(codeField)

    const submit = button('dp-mini dp-room-join', { 'data-room-join': 'true' }, function () {
      if (busy) return
      joinAddress = addressInput.value
      joinCode = codeInput.value
      const address = joinAddress.trim()
      const code = joinCode.trim()
      if (address === '' && code === '') {
        notice = '先填服务器地址和房间码；只填房间码会走局域网发现'
        ui.renderContent()
        return
      }
      busy = true
      notice = ''
      Promise.resolve(bridge.join({ address, code }, profileOf(ui), { identity: loadRoomIdentity() })).then(function (result) {
        busy = false
        if (result?.ok === true) {
          generation += 1
          cached = result
          fetchedAt = Date.now()
          joinMode = false
          if (result.endpoint !== null && typeof result.endpoint === 'object') {
            rememberRecentServer(result.endpoint)
          }
        } else {
          notice = failureText(result, '加入房间失败')
        }
        ui.renderContent()
      }).catch(function () {
        busy = false
        notice = '加入房间失败，检查地址、房间码和网络后再试'
        ui.renderContent()
      })
    })
    submit.textContent = busy ? '加入中…' : '加入'
    form.appendChild(submit)
    ui.content.appendChild(form)
    recentServerChips(ui)
    ui.content.appendChild(el('p', 'dp-room-note', '只填房间码会走局域网发现；也可以把完整邀请串粘贴到任一输入框：piggy://…、piggys://… 或 https://…/#房间码'))
    if (focusJoin) {
      focusJoin = false
      setTimeout(function () { try { addressInput.focus() } catch { /* 面板可能已经关了 */ } }, 0)
    }
  }

  identityLine(ui, bridge)
  statusLine(ui)
  errorLine(ui, notice)
}

function renderRoom(ui, bridge, status) {
  const card = el('div', 'dp-room-card')
  const top = el('div', 'dp-room-card-top')
  top.appendChild(el('b', 'dp-room-card-title', status.hosting ? '你的房间' : '已加入房间'))
  top.appendChild(el('span', 'dp-room-card-hosting', status.hosting ? '房主' : '客人'))
  card.appendChild(top)

  const codeRow = el('div', 'dp-room-code-row')
  const code = el('span', 'dp-room-code', 'PIG-' + status.code)
  codeRow.appendChild(code)
  const invite = typeof status.invite === 'string' ? status.invite : ''
  const copy = button('dp-mini dp-mini-plain dp-room-copy', { 'data-room-copy': 'true' }, function () {
    Promise.resolve(bridge.copy()).then(function (result) {
      notice = result?.ok === true ? (result.invite === true ? '邀请串已复制' : '房间码已复制') : '复制失败'
      ui.renderContent()
    }).catch(function () {
      notice = '复制失败'
      ui.renderContent()
    })
  })
  copy.textContent = invite !== '' ? '复制邀请' : '复制'
  codeRow.appendChild(copy)
  card.appendChild(codeRow)
  if (invite !== '') {
    card.appendChild(el('p', 'dp-room-hint', '朋友粘贴这条邀请串加入'))
    card.appendChild(el('div', 'dp-room-invite', invite))
    if (status.localPort > 0) {
      card.appendChild(el('p', 'dp-room-hint', '本机中继端口 ' + status.localPort + '；反向代理指到这个端口，对外地址保持 ' + status.publicUrl))
    }
  } else {
    card.appendChild(el('p', 'dp-room-hint', '同一局域网的朋友输入这个房间码就能加入'))
  }

  const players = Array.isArray(status.players) ? status.players : []
  const list = el('div', 'dp-room-players')
  players.slice(0, 6).forEach(function (player) {
    const row = el('div', 'dp-room-player')
    row.appendChild(el('span', 'dp-room-player-dot'))
    row.appendChild(el('span', 'dp-room-player-name', player.name + ' Lv.' + player.level))
    if (player.id === status.selfId) row.appendChild(el('span', 'dp-room-player-tag', '你'))
    else if (player.host === true) row.appendChild(el('span', 'dp-room-player-tag host', '房主'))
    list.appendChild(row)
  })
  if (players.length > 6) list.appendChild(el('div', 'dp-room-player more', '+ ' + (players.length - 6) + ' 只猪'))
  card.appendChild(list)
  ui.content.appendChild(card)

  const actions = el('div', 'dp-room-actions')
  const leave = button('dp-mini dp-mini-plain', { 'data-room-leave': 'true' }, function () {
    if (busy) return
    busy = true
    Promise.resolve(bridge.leave()).then(function () {
      busy = false
      generation += 1
      cached = { ok: true, inRoom: false }
      fetchedAt = Date.now()
      notice = ''
      ui.renderContent()
    }).catch(function () {
      busy = false
      notice = '离开房间失败'
      ui.renderContent()
    })
  })
  leave.textContent = '离开房间'
  actions.appendChild(leave)
  ui.content.appendChild(actions)
  ui.content.appendChild(el('p', 'dp-room-note', '朋友的猪会待在你的桌面上；离开联机会一起收起'))
  errorLine(ui, notice)
}

export function renderRoomTab(ui) {
  if (activeUi !== ui) fetchedAt = 0
  activeUi = ui
  const bridge = roomBridge()
  if (bridge === null) {
    ui.content.appendChild(el('div', 'dp-room-error', '联机需要桌面版 0.6.8 以上；网页版暂不支持。'))
    return
  }
  refresh(ui, bridge)
  if (cached !== null && cached.inRoom === true) renderRoom(ui, bridge, cached)
  else renderLobby(ui, bridge)
}
