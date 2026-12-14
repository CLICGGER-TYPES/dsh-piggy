// @ts-check
/** 共用的新版入口。只有 DSH 宿主能把工作投给另一只桌宠。 */
import { button, el } from './dom.js'
import { handler, session } from './external-session.js'
import { ensureStatus } from './external-status.js'
import { createOverlay, actions, heading, note } from './external-ui.js'
import { readStore, writeStore } from './storage.js'

export const PIGGY_URL = 'https://github.com/CLICGGER-TYPES/piggy'
export const PIGGY_RELEASES_URL = 'https://github.com/CLICGGER-TYPES/piggy/releases/latest'
export const PIGGY_QUARK_URL = 'https://pan.quark.cn/s/2c97245679ad'
export const MIGRATION_NOTICE_KEY = 'dsh-piggy:piggy-migration-notice-dismissed'
let migrationOverlay = null

function showAddress(ui, box, label, address, desktop) {
  if (!desktop) {
    const link = el('a', 'dp-btn', label)
    link.setAttribute('href', address)
    link.setAttribute('target', '_blank')
    link.setAttribute('rel', 'noopener noreferrer')
    return link
  }
  const copy = button('dp-btn', { 'data-piggy-migration-copy': address }, async () => {
    try {
      await navigator.clipboard.writeText(address)
      ui.showBubble('已复制地址，可粘贴到浏览器打开', 2600)
    } catch {
      const input = el('input', 'dp-setting-field')
      input.readOnly = true
      input.value = address
      input.setAttribute('aria-label', label + '，手动复制地址')
      box.appendChild(input)
      input.select?.()
      input.focus?.()
      copy.disabled = true
    }
  })
  copy.textContent = '复制' + label
  return copy
}

/** 显示一次性迁移说明；设置入口可随时再次打开。 */
export function showPiggyMigrationNotice(ui, desktop = false) {
  if (migrationOverlay !== null) return
  let overlay
  function dismiss() {
    writeStore(MIGRATION_NOTICE_KEY, 'dismissed')
    overlay.dispose()
    if (migrationOverlay === overlay) migrationOverlay = null
  }
  overlay = createOverlay(ui, {
    label: 'piggy 迁移说明',
    step: 'migration',
    onCancel: dismiss,
  })
  migrationOverlay = overlay
  const dialog = overlay.dialog
  heading(dialog, '桌面版已迁移到 piggy。')
  note(dialog, '先导出旧存档，再到新版「设置 → 存档同步」导入。旧版仍可使用。')
  const destinations = document.createElement('div')
  destinations.className = 'dp-actions'
  destinations.appendChild(showAddress(ui, destinations, 'GitHub Releases', PIGGY_RELEASES_URL, desktop))
  destinations.appendChild(showAddress(ui, destinations, '夸克网盘', PIGGY_QUARK_URL, desktop))
  dialog.appendChild(destinations)
  actions(dialog, [{ key: 'dismiss', label: '关闭', primary: true, onPick: dismiss }])
  overlay.focus('[data-external-action="dismiss"]')
}

export function maybeShowPiggyMigrationNotice(ui, desktop = false) {
  if (ui.view?.link?.workOnly || readStore(MIGRATION_NOTICE_KEY) !== null) return
  showPiggyMigrationNotice(ui, desktop)
}

export function linkPrompt(reason) {
  switch (reason) {
    case 'missing-marker':
    case 'stale-marker':
    case 'not-piggy':
    case 'work-unreachable':
      return '请先启动本机 piggy，再试一次'
    case 'no-work':
    case 'disabled':
      return '请在 piggy 开启本机工作事件'
    case 'queue-not-empty':
      return '请等原桌宠收完排队的工作'
    case 'already-merged':
    case 'busy':
      return '请先在外部桌宠中处理合并'
    case 'work-unauthorized':
    case 'work-unhealthy':
      return '工作接口验证失败，请重启 piggy'
    default:
      return '联动失败，请检查 DSH 后重试'
  }
}

function linkHint(linked, active, hasPig) {
  if (linked) return '正在转发 DSH 工作事件'
  if (session.linking) return '正在检查本机 piggy，请稍候'
  if (session.linkError) return linkPrompt(session.linkError)
  if (active) return '请启动本机 piggy，工作会自动补送'
  return hasPig ? '联动会暂存内嵌猪，只转发工作事件' : '无需拆盒，直接转发 DSH 工作事件'
}

function downloadEntry(ui, box, desktop) {
  if (!desktop) {
    const link = el('a', 'dp-btn', '下载与指南')
    link.setAttribute('href', PIGGY_URL)
    link.setAttribute('target', '_blank')
    link.setAttribute('rel', 'noopener noreferrer')
    return link
  }
  // 旧外壳限制外部跳转。剪贴板不可用时保留可选中的原网址。
  const copy = button('dp-btn dp-btn-wide', { 'data-piggy-copy': 'true' }, async () => {
    try {
      await navigator.clipboard.writeText(PIGGY_URL)
      ui.showBubble('已复制 piggy 下载地址', 2600)
    } catch {
      const url = el('input', 'dp-btn-wide')
      url.readOnly = true
      url.value = PIGGY_URL
      url.setAttribute('aria-label', '手动复制下载地址')
      box.appendChild(url)
      url.select?.()
      copy.disabled = true
    }
  })
  copy.textContent = '复制下载地址'
  return copy
}

export function renderPiggyTransition(ui, section, desktop) {
  const { box, head } = section(ui, '🚀 升级 / 联动新一代 Rust 版 piggy', '旧版界面已冻结，新玩法都在 piggy')
  box.setAttribute('data-piggy-transition', 'true')
  head.appendChild(el('small', 'dp-dim', '3D「我的家园」 · 联机聊天 · 动森语配音'))
  const actions = el('div', 'dp-ext-card-actions')
  if (!desktop) {
    session.ui = ui
    ensureStatus(session)
    const status = session.status
    const active = status?.mode === 'external' && status.workOnly
    const live = ui.view.link?.workOnly ? ui.view.link.state : null
    const linked = live ? live === 'connected' : active && status.connection === 'connected'
    const link = button('dp-mini', { 'data-piggy-link': 'true' }, handler.linkPiggy)
    link.textContent = linked ? '已联动 piggy' : session.linking ? '正在联动…' : '一键联动本机 piggy'
    link.disabled = Boolean(linked || session.busy || session.loading || !status)
    actions.appendChild(link)
    const message = el('small', 'dp-ext-state', linkHint(linked, active, ui.view.pig !== null))
    message.setAttribute('role', 'status')
    box.appendChild(message)
  }
  actions.appendChild(downloadEntry(ui, box, desktop))
  const guide = button('dp-btn', { 'data-piggy-migration-guide': 'true' }, () => showPiggyMigrationNotice(ui, desktop))
  guide.textContent = '查看迁移说明'
  actions.appendChild(guide)
  box.appendChild(actions)
}
