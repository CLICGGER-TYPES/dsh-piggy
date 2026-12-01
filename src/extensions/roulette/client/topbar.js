// @ts-check
/**
 * 合并后的牌桌顶栏：标题/金币/右上角入口，以及可折叠的本局设置条。
 * 旧大厅的「好友联机 / 4 人桌 / 规则」都收进右上角「⋯」浮层，
 * 「进入牌桌」不再需要单独一步：扩展默认打开就是这张牌桌。
 */

import { action, coinPill } from './ui.js'

export function renderTop(app, game, data) {
  const match = data.match
  const head = app.el('header', 'rt-head rt-top')
  const brand = app.el('div', 'rt-brand')
  brand.appendChild(app.el('div', 'rt-title', 'AI 对战'))
  brand.appendChild(app.el('div', 'rt-sub', match === null
    ? '6 巢 · 真实金币 · 玩具轮盘'
    : 'AI 对战 · 第 ' + match.round + ' 局 · ' + (data.settings.format === 'bestOf3' ? '三局两胜' : '单局')))
  head.appendChild(brand)
  head.appendChild(coinPill(app, data))
  if (match === null) {
    // 入口只留一个设置按钮；悬停/点击后进单独设置页，不再在牌桌上展开下拉。
    head.appendChild(action(app, 'rt-settings-btn', {
      'data-op': 'settings',
      'aria-label': '设置',
    }, '设置', function () { game.openSettings('table') }))
  } else {
    const more = action(app, 'rt-more', {
      'data-op': 'more',
      'aria-label': '更多入口',
      'aria-expanded': game.ui.menu ? 'true' : 'false',
    }, '⋯', function () { game.toggleMenu() })
    head.appendChild(more)
  }
  return head
}

function menuItem(app, name, note, op, onClick, options = {}) {
  const node = app.button('rt-menu-item' + (options.locked ? ' rt-menu-locked' : '') + (options.danger ? ' rt-menu-danger' : ''), {
    'data-op': op,
    'aria-label': name + '，' + note,
    'aria-disabled': options.locked ? 'true' : 'false',
  }, onClick)
  const copy = app.el('span', 'rt-menu-copy')
  copy.appendChild(app.el('b', null, name))
  copy.appendChild(app.el('span', null, note))
  node.appendChild(copy)
  if (options.locked) node.appendChild(app.el('span', 'rt-menu-lock'))
  return node
}

/** 右上角浮层；点某一项后由动作自己关掉菜单。 */
export function renderMore(app, game, data) {
  if (!game.ui.menu || data.match === null) return null
  const match = data.match
  const pop = app.el('div', 'rt-menu-pop')
  pop.setAttribute('role', 'menu')
  pop.setAttribute('aria-label', '更多入口')
  pop.appendChild(app.el('span', 'rt-menu-title', '更多'))
  pop.appendChild(menuItem(app, '规则', '装弹 / 转轮 / 让枪 / 结算', 'rules', function () {
    game.openRules('table')
  }))
  if (match !== null && match.stage !== 'matchOver') {
    pop.appendChild(menuItem(app, '认输离开', '本场底池归 AI', 'forfeit', function () {
      game.closeMenu()
      game.requestLeave()
    }, { danger: true }))
  }
  return pop
}


