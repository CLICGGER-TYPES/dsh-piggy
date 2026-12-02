// @ts-check
/**
 * 「扩展」App（设计见 docs/design/extension-center.md、docs/design/extension-download.md）。
 *
 * 上半「本地扩展」：已安装的扩展，每个可以开关、删除（删除先在卡片里确认一次，清掉它的数据）。
 * 下半「在线扩展」：从 GitHub 上的扩展目录读；删掉的内置扩展在这里「重新安装」，
 * 我们发布的新扩展在这里「下载」。
 * 下载来的扩展自己的 App 页（页签 ext:<key>）也从这里转出去。
 */
import { button, el } from '../dom.js'
import { renderAssetPacks } from '../ext-asset-ui.js'
import { renderDownloadedApp } from '../ext-apps.js'
import { importCard } from '../ext-import.js'
import { arr, obj, str } from '../values.js'
import { isExternalMode } from '../external-link.js'

/** 正在确认删除哪个扩展。 */
var confirming = null
/** 在线目录：loading / 读到的 / 出错。 */
var online = { loading: false, loaded: false, error: '', entries: /** @type {any[]} */ ([]), stamp: '' }
/**
 * 下载状态。放在模块上，因为面板每 4 秒轮询重画一次：
 * 存在函数局部的话，重画就把「下载中」抹掉，用户看到的就是点了没反应。
 * key 正在下、failed 上次失败的是谁、error 失败原因（留在卡片上，配一个「重试」）。
 */
var download = { key: '', failed: '', error: '' }
/** 扩展页当前分栏和管理态；面板轮询重绘后不能丢。 */
var tab = 'local'
var managing = false

/** 点「下载 / 更新」：立刻变成「下载中…」，失败就留在卡片上等重试。 */
function startInstall(ui, key) {
  if (download.key !== '') return
  download = { key: key, failed: '', error: '' }
  ui.renderContent()
  Promise.resolve(ui.send('installExtension', { key: key })).then(function (result) {
    if (download.key !== key) return
    if (result !== null && result !== undefined && result.ok === false) {
      download = { key: '', failed: key, error: str(result.message, '') || '下载失败，稍后再试' }
    } else if (result === null || result === undefined) {
      download = { key: '', failed: key, error: '刚才没能送到宿主，再点一次' }
    } else {
      download = { key: '', failed: '', error: '' }
    }
    online.loaded = false
    ui.renderContent()
  })
}

/** 本地装了哪些、什么版本：一变（装上、删掉、更新完）就重新读在线目录。 */
function stampOf(view) {
  return view.extensions.map(function (extension) { return extension.key + '@' + extension.version + ':' + extension.installed }).join(',')
}

/** 关掉时会顺带收尾的事，提前写在卡片上。 @param {any} view @param {string} key */
function closingNote(view, key) {
  if (key === 'pomodoro' && view.pomodoro !== null && view.pomodoro.active) return '正在专注：关掉会放弃这一个，不给奖励'
  if (key === 'fishing' && view.activity?.kind === 'fishing') return '猪正在外面钓鱼：关掉会把它叫回来，鱼饵退回'
  return ''
}

/** 删掉会清什么，确认时说清楚。 */
var CLEARS = { pomodoro: '今天和累计的番茄数', fishing: '鱼篓里的鱼、图鉴里的鱼、背包里的鱼饵' }

function loadOnline(ui, force) {
  if (online.loading || typeof fetch !== 'function') return
  online.loading = true
  fetch('/dsh-piggy/extensions/online' + (force ? '?force=1' : ''), { cache: 'no-store' })
    .then(function (response) { return response.json() })
    .then(function (data) {
      var body = obj(data)
      online = { loading: false, loaded: true, error: str(body.error, ''), entries: arr(body.entries).filter(function (entry) { return typeof obj(entry).key === 'string' }), stamp: stampOf(ui.view) }
    })
    .catch(function () { online = { loading: false, loaded: true, error: '连不上', entries: online.entries, stamp: stampOf(ui.view) } })
    .then(function () { if (['home', 'settings', 'extensions'].includes(ui.tab)) ui.renderContent() })
}

const downloading = key => download.key === key

/** 卡片上那个按钮的文案：正在下 / 上次失败改成重试 / 平时的名字。 */
function installLabel(key, normal) {
  if (downloading(key)) return '下载中…'
  return download.failed === key ? '重试' : normal
}

/** 主菜单与设置共用的扩展更新红点。 */
export function extensionUpdateAvailable(ui) {
  // 外部模式不请求在线目录，也不在设置方块上冒「有更新」的红点。
  if (isExternalMode(ui.view)) return false
  if (!online.loaded || online.stamp !== stampOf(ui.view)) loadOnline(ui, false)
  return online.loaded && online.stamp === stampOf(ui.view) && online.entries.some(function (entry) {
    return entry.update === true && ui.view.extensions.some(function (extension) { return extension.key === entry.key && extension.installed })
  })
}

export function renderExtensionsTab(ui) {
  if (String(ui.tab).startsWith('ext:')) { renderDownloadedApp(ui, String(ui.tab).slice(4)); return }
  const external = isExternalMode(ui.view)
  if (!external && (!online.loaded || online.stamp !== stampOf(ui.view))) loadOnline(ui, false)
  if (external) { tab = 'local'; managing = false }

  const local = ui.view.extensions.filter(function (extension) { return extension.installed })
  if (local.length === 0) managing = false
  const onlineEntries = online.entries.filter(function (entry) {
    return !local.some(function (extension) { return extension.key === entry.key })
  })
  const root = el('div', 'dp-ext dp-ext-c' + (managing ? ' manage' : ''))

  if (!external) {
    const bar = el('div', 'dp-ext-bar')
    const tabs = el('div', 'dp-ext-tabs')
    tabs.appendChild(tabButton(ui, 'local', '本地 ' + local.length))
    tabs.appendChild(tabButton(ui, 'online', online.loaded ? '在线 ' + onlineEntries.length : '在线'))
    bar.appendChild(tabs)
    if (tab === 'local' && local.length > 0) {
      const manageBtn = button('dp-ext-manage', { 'data-ext-manage': 'true', 'aria-pressed': String(managing) }, function () {
        managing = !managing
        ui.renderContent()
      })
      manageBtn.textContent = managing ? '完成' : '管理'
      bar.appendChild(manageBtn)
    }
    root.appendChild(bar)
  }

  const localPage = el('div', 'dp-ext-page' + (tab === 'local' || external ? ' active' : ''))
  localPage.setAttribute('data-ext-page', 'local')
  localPage.appendChild(el('p', 'dp-ext-intro', external
    ? '外部桌宠模式只显示已安装扩展；安装、更新和删除请到桌面版。'
    : managing ? '管理模式：更新或删除；开关暂时收起。' : '默认只开关；更新或删除点「管理」。'))
  if (external) {
    for (let i = 0; i < local.length; i += 1) localPage.appendChild(localRow(ui, local[i], true))
    localPage.appendChild(el('div', 'dp-ext-later', '安装、更新和删除扩展请到桌面版；这里的开关仍然可用。'))
  } else {
    for (let i = 0; i < local.length; i += 1) localPage.appendChild(localRow(ui, local[i], false))
    if (local.length === 0) localPage.appendChild(el('div', 'dp-ext-later', '一个扩展都没装'))
    localPage.appendChild(importCard(ui))
    localPage.appendChild(el('p', 'dp-ext-footnote', '开关只暂停，数据保留；删除会清空该玩法数据。'))
  }
  root.appendChild(localPage)

  if (!external) {
    const onlinePage = el('div', 'dp-ext-page' + (tab === 'online' ? ' active' : ''))
    onlinePage.setAttribute('data-ext-page', 'online')
    onlinePage.appendChild(el('p', 'dp-ext-intro', '下载后回「本地」页开关；在线目录只显示未安装的扩展。'))
    const head = el('div', 'dp-ext-online-head')
    const refresh = button('dp-mini dp-mini-plain', { 'data-ext-refresh': 'true' }, function () { loadOnline(ui, true); ui.renderContent() })
    refresh.textContent = online.loading ? '读取中…' : '🔄 刷新'
    refresh.disabled = online.loading
    head.appendChild(refresh)
    onlinePage.appendChild(head)
    renderOnline(ui, onlinePage, onlineEntries)
    root.appendChild(onlinePage)
  }
  ui.content.appendChild(root)
}

function tabButton(ui, key, label) {
  const node = button('dp-ext-tab' + (tab === key ? ' active' : ''), { 'data-ext-tab': key }, function () {
    tab = key
    if (key === 'online') managing = false
    ui.renderContent()
  })
  node.textContent = label
  return node
}

function localRow(ui, extension, external) {
  const row = el('div', 'dp-ext-row')
  row.setAttribute('data-extension', extension.key)
  if (extension.description) row.setAttribute('title', extension.description)
  const head = el('div', 'dp-ext-row-head')
  head.appendChild(el('span', 'dp-ext-emoji', extension.emoji))
  const meta = el('div', 'dp-ext-row-copy')
  const version = extension.builtin ? '' : extension.version ? ' ' + extension.version : ''
  const name = el('b', null, extension.label + version + (extension.local ? ' · 本地导入' : ''))
  meta.appendChild(name)
  const sub = extension.builtin ? '内置玩法' : extension.description || '扩展'
  meta.appendChild(el('small', 'dp-ext-row-sub', sub))
  head.appendChild(meta)
  const actions = el('div', 'dp-ext-actions')
  const toggle = button('dp-switch', { 'data-extension-toggle': extension.key, 'aria-pressed': String(extension.on) }, function () {
    ui.send('setExtension', { key: extension.key, on: !extension.on })
  })
  toggle.appendChild(el('span', 'dp-switch-knob'))
  toggle.appendChild(el('span', 'dp-switch-text', extension.on ? '开' : '关'))
  actions.appendChild(toggle)
  const manageActions = el('div', 'dp-ext-manage-actions')
  const newer = online.entries.find(function (entry) { return entry.key === extension.key && entry.update === true })
  if (newer && !external) {
    const update = button('dp-mini', { 'data-ext-update': extension.key }, function () { startInstall(ui, extension.key) })
    update.textContent = installLabel(extension.key, '更新')
    update.disabled = download.key !== ''
    manageActions.appendChild(update)
  }
  if (!external) {
    if (confirming === extension.key) {
      const yes = button('dp-mini dp-ext-danger', { 'data-ext-remove-yes': extension.key }, function () {
        confirming = null
        online.loaded = false
        ui.send('removeExtension', { key: extension.key })
      })
      yes.textContent = '删除'
      const no = button('dp-mini dp-mini-plain', { 'data-ext-remove-no': extension.key }, function () { confirming = null; ui.renderContent() })
      no.textContent = '算了'
      manageActions.appendChild(yes)
      manageActions.appendChild(no)
    } else {
      const remove = button('dp-mini dp-mini-plain dp-ext-remove', { 'data-ext-remove': extension.key }, function () { confirming = extension.key; ui.renderContent() })
      remove.textContent = '删除'
      manageActions.appendChild(remove)
    }
  }
  actions.appendChild(manageActions)
  row.appendChild(head)
  row.appendChild(actions)

  const note = extension.on ? closingNote(ui.view, extension.key) : ''
  if (note) row.appendChild(el('div', 'dp-ext-row-note', note))
  if (extension.error) row.appendChild(el('div', 'dp-ext-row-note', '加载出错：' + extension.error))
  if (download.failed === extension.key) row.appendChild(el('div', 'dp-ext-row-note', '没装上：' + download.error))
  if (confirming === extension.key) {
    row.appendChild(el('div', 'dp-ext-confirm', '删掉会清空' + (CLEARS[extension.key] ?? '它的数据') + '，确定吗？'))
  }
  const assetPacks = renderAssetPacks(ui, extension)
  if (assetPacks !== null) {
    const extra = el('div', 'dp-ext-extra')
    extra.appendChild(assetPacks)
    row.appendChild(extra)
  }
  return row
}

function renderOnline(ui, page, entries) {
  if (!online.loaded) { page.appendChild(el('div', 'dp-ext-later', '正在读取在线扩展……')); return }
  if (online.error && entries.length === 0) { page.appendChild(el('div', 'dp-ext-later', '读不到在线扩展目录（' + online.error + '），稍后点刷新')); return }
  if (entries.length === 0) { page.appendChild(el('div', 'dp-ext-later', '在线的扩展都装好了，以后有新的会出现在这里')); return }
  for (let i = 0; i < entries.length; i += 1) {
    const entry = entries[i]
    const row = el('div', 'dp-ext-row')
    row.setAttribute('data-online-extension', entry.key)
    if (entry.description) row.setAttribute('title', str(entry.description, ''))
    const head = el('div', 'dp-ext-row-head')
    head.appendChild(el('span', 'dp-ext-emoji', str(entry.emoji, '🧩')))
    const meta = el('div', 'dp-ext-row-copy')
    meta.appendChild(el('b', null, str(entry.label, entry.key) + (entry.builtin ? ' · 内置' : ' ' + str(entry.version, ''))))
    meta.appendChild(el('small', 'dp-ext-row-sub', str(entry.description, '') || (entry.builtin ? '内置玩法' : '在线扩展')))
    head.appendChild(meta)
    const get = button('dp-mini', { 'data-ext-install': entry.key }, function () { startInstall(ui, entry.key) })
    get.textContent = installLabel(entry.key, entry.builtin ? '重新安装' : '下载')
    get.disabled = downloading(entry.key) || download.key !== '' || (entry.blocked !== null && entry.blocked !== undefined)
    head.appendChild(get)
    row.appendChild(head)
    if (download.failed === entry.key) row.appendChild(el('div', 'dp-ext-row-note', '没装上：' + download.error))
    if (entry.blocked === 'game-too-old') row.appendChild(el('div', 'dp-ext-row-note', '需要游戏 v' + str(entry.minGame, '') + '，先更新游戏'))
    else if (entry.builtin) row.appendChild(el('div', 'dp-ext-row-note', '代码在游戏里，装回来不用下载，从零开始'))
    else if (downloading(entry.key)) row.appendChild(el('div', 'dp-ext-row-note', '正在下载，网络慢的时候要等一会儿'))
    page.appendChild(row)
  }
}
