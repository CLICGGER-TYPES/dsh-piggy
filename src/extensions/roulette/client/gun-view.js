// @ts-check
/** 整枪图：入口的静态枪身，以及转轮停稳后的整枪对峙场景。 */

import { assetImage } from './ui.js'

/** 三张图同一画布：revolver-v6 底图，2c 转轮已停，3b 开过枪留烟。 */
const GUN_ART = {
  idle: { asset: 'revolver-v6.webp', label: '转轮前', note: '弹巢未转' },
  spun: { asset: 'revolver-spun-2c.png', label: '转轮已停', note: '下一枪未知' },
  spent: { asset: 'revolver-smoke-3b.png', label: '已开枪', note: '弹巢留烟' },
}

/** 只看本局进度，不读子弹位置：装弹中→底图，停轮→2c，本局开过枪→3b。 */
export function gunState(game, match) {
  if (match === null || match.stage === 'arming' || match.stage === 'idle') return 'idle'
  if (match.round > 0 && game.ui.firedRound === match.round) return 'spent'
  return 'spun'
}

export function renderGun(app, game, data) {
  const match = data.match
  const state = gunState(game, match)
  const art = GUN_ART[state]
  const stage = app.el('div', 'rt-gun-strip rt-gun-' + state)
  stage.setAttribute('data-gun-state', state)
  stage.setAttribute('role', 'img')
  stage.setAttribute('aria-label', '枪身状态：' + (match === null ? '准备开局' : art.label) + '，' + (match === null ? '点下面开始' : art.note))
  const img = assetImage(app, art.asset, 'rt-gun-strip-img')
  img.setAttribute('data-gun-art', art.asset)
  stage.appendChild(img)
  const tag = app.el('div', 'rt-gun-tag')
  tag.appendChild(app.el('b', null, match === null ? '准备开局' : art.label))
  tag.appendChild(app.el('span', null, match === null ? '点下面开始' : art.note))
  stage.appendChild(tag)
  return stage
}

function pigSlot(app, className, label) {
  const slot = app.el('div', 'rt-duel-pig ' + className)
  const art = typeof app.pigArt === 'function' ? app.pigArt() : null
  if (art) {
    const img = app.el('img', 'rt-duel-pig-img')
    img.src = art
    img.alt = ''
    slot.appendChild(img)
  } else {
    slot.appendChild(app.el('span', 'rt-duel-pig-emoji', '🐷'))
  }
  slot.appendChild(app.el('span', 'rt-duel-label', label))
  return slot
}

/**
 * 转轮停稳后的对峙图：整枪在中间，左边侦探猪、右边你；枪口朝当前回合的人。
 * 装弹阶段不画这张图，只保留可点的弹巢特写。
 */
export function renderDuel(app, game, data) {
  const match = data.match
  const state = gunState(game, match)
  const art = GUN_ART[state]
  const target = match !== null && match.turn === 'you' ? 'you' : 'ai'
  const scene = app.el('div', 'rt-duel rt-duel-' + target + ' rt-duel-' + state)
  scene.setAttribute('data-gun-state', state)
  scene.setAttribute('data-gun-art', art.asset)
  scene.setAttribute('role', 'img')
  scene.setAttribute('aria-label', '枪口朝向' + (target === 'you' ? '你' : '侦探猪') + '，' + art.label)
  scene.appendChild(assetImage(app, 'duel-west.webp', 'rt-duel-bg'))
  scene.appendChild(pigSlot(app, 'rt-duel-pig-ai', '侦探猪'))
  scene.appendChild(pigSlot(app, 'rt-duel-pig-you', '你'))
  const gun = app.el('div', 'rt-duel-gun-wrap')
  gun.appendChild(assetImage(app, art.asset, 'rt-duel-gun'))
  scene.appendChild(gun)
  scene.appendChild(app.el('div', 'rt-duel-turn', target === 'you' ? '枪口朝你' : '枪口朝侦探猪'))
  if (match.bulletCount > 0) {
    const ammo = app.el('div', 'rt-duel-ammo')
    ammo.appendChild(app.el('span', null, '剩'))
    ammo.appendChild(app.el('b', null, String(match.bulletsLeft)))
    ammo.appendChild(app.el('span', null, '发'))
    scene.appendChild(ammo)
  }
  return scene
}
