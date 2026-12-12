// @ts-check
/** 共用的新版入口。只有 DSH 宿主能把工作投给另一只桌宠。 */
import { button, el } from './dom.js'
import { handler, session } from './external-session.js'
import { ensureStatus } from './external-status.js'

export const PIGGY_URL = 'https://github.com/CLICGGER-TYPES/piggy'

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
  box.appendChild(actions)
}
