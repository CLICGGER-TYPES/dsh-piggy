import { petHandEnabled, setPetHandEnabled } from '../pet-hand-settings.js'
// @ts-check
/**
 * 设置：显示偏好留在本机，免打扰与离线喂食跟随存档。
 * 每项一行：标题 + 一句说明 + 对应控件。大小用连续比例，代理用下拉选择。以前每个选项单独占一行、
 * 各带一个「使用」按钮，小猪大小一项就四行，用户反馈「菜单设计不合理」（2026-10-04）。
 */
import { button, el } from '../dom.js'
import { autoCollapseEnabled, setAutoCollapse } from '../auto-collapse.js'
import { desktopShell } from '../desktop-shell.js'
import { stageShell } from '../stage-shell.js'
import { emojiStyle, hasBundledEmoji, setEmojiStyle, applyEmojiStyle } from '../emoji-style.js'
import { pigSize, setPigSize, syncPigSize } from '../pig-size.js'
import { applyBubbleSize, setBubbleSize } from '../bubble-size.js'
import { setWalk, walkEnabled } from '../life.js'
import { nicknameEnabled, setNicknameEnabled } from '../nickname.js'
import { exportLogs } from '../log-export.js'
import { feelMode, setFeelMode, soundSettings, setSoundSettings } from '../feel/settings.js'
import { unlockSound } from '../sound.js'
import { str } from '../values.js'
import { renderProxySettings } from './proxy.js'
import { renderFullscreenSettings } from './fullscreen.js'
import { extensionUpdateAvailable } from './extensions.js'
import { renderSaveTransferSettings } from '../save-transfer.js'
import { renderOwnerPigSettings } from '../owner-pigs.js'
import { renderCloudSaveSettings } from './cloud-save.js'
import { renderOwnerCloudSaveSettings } from '../owner-cloud-save.js'
import { renderOwnerNetworkSettings } from '../owner-network.js'
import { renderPiggyTransition } from '../piggy-transition.js'
import { renderExternalPetSettings } from '../external-pet.js'
import { renderExternalDesktopSettings } from '../external-desktop.js'

/** 桌面外壳和整屏舞台都通过同一个回调重排；网页版两个都没有。 */
function syncGeometry() {
  desktopShell()?.syncGeometry?.()
  stageShell()?.syncGeometry?.()
}

/** 一项设置：标题、说明，下面放控件。 */
function section(ui, title, note) {
  const box = el('div', 'dp-set')
  const head = el('div', 'dp-set-head')
  head.appendChild(el('b', null, title))
  if (note) head.appendChild(el('small', 'dp-dim', note))
  box.appendChild(head)
  ui.content.appendChild(box)
  return { box, head }
}

/** 一排分段按钮；当前选中的那个按下去、不能再点。 */
function segmented({ box }, attr, options, current, onPick) {
  const row = el('div', 'dp-seg')
  for (const option of options) {
    const pick = button('dp-seg-btn', { [attr]: option.key, 'aria-pressed': String(option.key === current) }, function () { onPick(option.key) })
    pick.textContent = option.label
    pick.disabled = option.key === current
    row.appendChild(pick)
  }
  box.appendChild(row)
}

/** 新装 DSH 还没有小猪，纸盒页也要能直接切换。 */
export function renderPiggyGuide(ui) {
  renderPiggyTransition(ui, section, desktopShell() !== null || stageShell() !== null)
}

export function renderSettingsTab(ui) {
  renderPiggyGuide(ui)
  // 仅转发事件时没有远端游戏面板，也没有可以操作的本地存档。
  if (ui.view.link?.workOnly) {
    renderExternalPetSettings(ui, section)
    return
  }

  // 更新：从主菜单收进设置（G 批次）。有新正式版时带红点，点进去还是原来的更新面板。
  const notice = ui.updateNotice
  const fresh = notice?.unread === true && notice.latest !== null
  const update = section(ui, '更新', fresh ? '有新版本 v' + notice.latest.version : '查看版本、更新或换回旧版本')
  const go = button('dp-mini dp-update-entry', { 'data-open-update': 'true' }, function () { ui.select('update') })
  go.textContent = '🔄 更新'
  if (fresh) go.appendChild(el('b', 'dp-tile-badge dp-update-dot', '!'))
  update.head.appendChild(go)

  const extFresh = extensionUpdateAvailable(ui)
  const extensions = section(ui, '扩展', '本地玩法、开关与在线扩展')
  const openExtensions = button('dp-mini dp-update-entry', { 'data-open-extensions': 'true' }, function () { ui.select('extensions') })
  openExtensions.textContent = '🧩 扩展'
  if (extFresh) openExtensions.appendChild(el('b', 'dp-tile-badge dp-update-dot', '!'))
  extensions.head.appendChild(openExtensions)

  renderSaveTransferSettings(ui, section)
  renderOwnerPigSettings(ui, section)
  renderCloudSaveSettings(ui, section)
  renderOwnerCloudSaveSettings(ui, section)
  renderOwnerNetworkSettings(ui, section)

  // 外部桌宠入口固定在「存档」之后、「小猪大小」之前（设计 4.1）。
  // 只在 DSH 网页版显示；桌面版设置里是「外部连接」，不当成自己连自己。
  if (desktopShell() === null && stageShell() === null) renderExternalPetSettings(ui, section)
  else renderExternalDesktopSettings(ui, section, desktopShell()?.external ?? stageShell()?.external)

  const size = section(ui, '小猪大小', '普通猪、皮肤和睡姿一起调整；只改这台设备，不改存档')
  const sizeRow = el('div', 'dp-size-control')
  const percent = /** @type {HTMLInputElement} */ (el('input', 'dp-size-value'))
  percent.type = 'number'
  percent.value = String(Math.round(pigSize() * 100))
  percent.setAttribute('aria-label', '小猪大小百分比')
  percent.setAttribute('data-pig-scale', 'true')
  function applySize(value) {
    if (!Number.isFinite(value) || value <= 0) { percent.value = String(Math.round(pigSize() * 100)); return }
    const stageSize = ui.view.hatched ? ui.view.pig.stage.size : ui.view.boxStage.size
    const geometry = desktopShell()?.geometry?.()
    const area = geometry?.workArea
    const available = Math.min(area?.width || window.screen?.availWidth || window.innerWidth, area?.height || window.screen?.availHeight || window.innerHeight)
    const scale = Math.min(value / 100, available / (stageSize * 2))
    setPigSize(scale)
    percent.value = String(Math.round(scale * 100))
    syncPigSize(ui.host, stageSize)
    ui.fitPanel()
    syncGeometry()
  }
  for (const { key, label, delta } of [{ key: 'minus', label: '−', delta: -10 }, { key: 'plus', label: '+', delta: 10 }]) {
    const control = button('dp-size-step', { 'data-pig-size-step': key, 'aria-label': delta < 0 ? '缩小小猪' : '放大小猪' }, () => applySize(Math.max(10, Math.round(pigSize() * 100) + delta)))
    control.textContent = label
    if (delta < 0) sizeRow.appendChild(control)
    else {
      const value = el('label', 'dp-size-percent')
      value.appendChild(percent)
      value.appendChild(el('span', null, '%'))
      sizeRow.appendChild(value)
      sizeRow.appendChild(control)
    }
  }
  percent.addEventListener('change', () => applySize(Number(percent.value)))
  percent.addEventListener('keydown', event => { if (event.key === 'Enter') { applySize(Number(percent.value)); percent.blur() } })
  size.box.appendChild(sizeRow)

  const speechSize = section(ui, '气泡大小', '文字和回复按钮一起调整；只改这台设备，不影响小猪大小')
  const speechRow = el('div', 'dp-size-control')
  const speechPercent = /** @type {HTMLInputElement} */ (el('input', 'dp-size-value'))
  speechPercent.type = 'number'
  speechPercent.min = '10'
  speechPercent.step = '10'
  speechPercent.value = String(Math.round(applyBubbleSize(ui.host) * 100))
  speechPercent.setAttribute('aria-label', '气泡大小百分比')
  speechPercent.setAttribute('data-bubble-scale', 'true')
  function applySpeechSize(value) {
    if (Number.isFinite(value) && value > 0) setBubbleSize(value / 100)
    speechPercent.value = String(Math.round(applyBubbleSize(ui.host) * 100))
    ui.fitPanel()
    syncGeometry()
  }
  const speechMinus = button('dp-size-step', { 'data-bubble-size-step': 'minus', 'aria-label': '缩小气泡' }, () => applySpeechSize(Math.max(10, Math.round(applyBubbleSize(ui.host) * 100) - 10)))
  speechMinus.textContent = '−'
  const speechValue = el('label', 'dp-size-percent')
  speechValue.appendChild(speechPercent)
  speechValue.appendChild(el('span', null, '%'))
  const speechPlus = button('dp-size-step', { 'data-bubble-size-step': 'plus', 'aria-label': '放大气泡' }, () => applySpeechSize(Math.round(applyBubbleSize(ui.host) * 100) + 10))
  speechPlus.textContent = '+'
  speechRow.appendChild(speechMinus)
  speechRow.appendChild(speechValue)
  speechRow.appendChild(speechPlus)
  speechPercent.addEventListener('change', () => applySpeechSize(Number(speechPercent.value)))
  speechPercent.addEventListener('keydown', event => { if (event.key === 'Enter') { applySpeechSize(Number(speechPercent.value)); speechPercent.blur() } })
  speechSize.box.appendChild(speechRow)

  // 手感：标准 / 轻柔 / 关闭。只改这台设备；系统「减少动态效果」时强制关闭。
  const feel = section(ui, '手感', '拖动、落地和摸猪时的挤压回弹；只改这台设备')
  segmented(feel, 'data-feel-mode', [
    { key: 'full', label: '标准' },
    { key: 'soft', label: '轻柔' },
    { key: 'off', label: '关闭' },
  ], feelMode(), function (key) {
    setFeelMode(key)
    ui.renderContent()
  })

  const handOn = petHandEnabled()
  const hand = section(ui, '摸摸小手', '显示抚摸的小手；关闭后小猪仍会轻轻下沉、回位')
  const handToggle = button('dp-switch', { 'data-pet-hand': handOn ? 'on' : 'off', 'aria-pressed': String(handOn), 'aria-label': '摸摸小手' }, function () {
    setPetHandEnabled(!petHandEnabled())
    ui.renderContent()
  })
  handToggle.appendChild(el('span', 'dp-switch-knob'))
  handToggle.appendChild(el('span', 'dp-switch-text', handOn ? '开' : '关'))
  hand.head.appendChild(handToggle)

  const nickOn = nicknameEnabled()
  const nick = section(ui, '显示昵称', '桌面猪和朋友猪头顶显示名字；只改这台设备')
  const nickToggle = button('dp-switch', { 'data-nickname': nickOn ? 'on' : 'off', 'aria-pressed': String(nickOn), 'aria-label': '显示昵称' }, function () {
    setNicknameEnabled(!nicknameEnabled())
    ui.renderContent()
  })
  nickToggle.appendChild(el('span', 'dp-switch-knob'))
  nickToggle.appendChild(el('span', 'dp-switch-text', nickOn ? '开' : '关'))
  nick.head.appendChild(nickToggle)

  // 音效：默认关；打开后才有声音。免打扰时不响（核心状态，见 index）。
  const soundPrefs = soundSettings()
  const sound = section(ui, '音效', '拎起、落地、摸摸的声音；免打扰时不响')
  const soundToggle = button('dp-switch', { 'data-sound': soundPrefs.on ? 'on' : 'off', 'aria-pressed': String(soundPrefs.on) }, function () {
    const next = setSoundSettings({ on: !soundPrefs.on })
    if (next.on) unlockSound()
    ui.renderContent()
  })
  soundToggle.appendChild(el('span', 'dp-switch-knob'))
  soundToggle.appendChild(el('span', 'dp-switch-text', soundPrefs.on ? '开' : '关'))
  sound.head.appendChild(soundToggle)
  segmented(sound, 'data-sound-volume', [
    { key: '0', label: '轻' },
    { key: '1', label: '中' },
    { key: '2', label: '响' },
  ], String(soundPrefs.volume), function (key) {
    setSoundSettings({ volume: Number(key) })
    ui.renderContent()
  })

  // 网页版和桌面版都自带了这套 emoji，所以两边都能选（旧外壳没有这个字体，就不显示）。
  if (hasBundledEmoji()) {
    const emoji = section(ui, 'Emoji 样式', '内置是随游戏附带的一整套 Noto 彩色 emoji，各系统看起来一样')
    segmented(emoji, 'data-emoji-style', [
      { key: 'bundled', label: '内置' },
      { key: 'system', label: '系统自带' },
    ], emojiStyle(), function (key) {
      setEmojiStyle(key)
      applyEmojiStyle(ui.host)
      ui.renderContent()
    })
  }

  // 免打扰跟着存档（猪自己的状态），从状态页挪到设置（G 批次）。
  const quiet = section(ui, '免打扰', '开着时猪不主动说话、不报日常消息；生病和意外照常提醒')
  const quietOn = ui.view.dialogue.quiet === true
  const quietToggle = button('dp-switch', { 'data-quiet': quietOn ? 'on' : 'off', 'aria-pressed': String(quietOn) }, function () {
    ui.send('quiet', { on: !quietOn })
  })
  quietToggle.appendChild(el('span', 'dp-switch-knob'))
  quietToggle.appendChild(el('span', 'dp-switch-text', quietOn ? '开' : '关'))
  quiet.head.appendChild(quietToggle)

  const feeding = section(ui, '离线自动照顾', '')
  const feedingOn = ui.view.dialogue.isOfflineFeedEnabled !== false
  const feedingToggle = button('dp-switch', { 'data-offline-feed': String(feedingOn), 'aria-pressed': String(feedingOn) }, function () {
    ui.send('offlineFeed', { on: !feedingOn })
  })
  feedingToggle.appendChild(el('span', 'dp-switch-knob'))
  feedingToggle.appendChild(el('span', 'dp-switch-text', feedingOn ? '开' : '关'))
  feeding.head.appendChild(feedingToggle)

  const close = section(ui, '点击别处时收起面板', '网页版点面板外、桌面版切到其他窗口时收起')
  const on = autoCollapseEnabled()
  const toggle = button('dp-switch', { 'data-auto-collapse': String(!on), 'aria-pressed': String(on) }, function () {
    setAutoCollapse(!autoCollapseEnabled())
    ui.renderContent()
  })
  toggle.appendChild(el('span', 'dp-switch-knob'))
  toggle.appendChild(el('span', 'dp-switch-text', on ? '开' : '关'))
  close.head.appendChild(toggle)

  // 桌面散步：桌面版和整屏舞台都能走（G 批次，默认关）。
  if (desktopShell() !== null || stageShell()?.walk === true) {
    const walk = section(ui, '桌面散步', '每 10–20 分钟沿屏幕底边走一段再走回来；拖它、开着面板、免打扰时不走')
    const walking = walkEnabled()
    const walkToggle = button('dp-switch', { 'data-walk': String(!walking), 'aria-pressed': String(walking) }, function () {
      setWalk(!walkEnabled())
      ui.renderContent()
    })
    walkToggle.appendChild(el('span', 'dp-switch-knob'))
    walkToggle.appendChild(el('span', 'dp-switch-text', walking ? '开' : '关'))
    walk.head.appendChild(walkToggle)
  }

  // 整屏舞台的外壳能力从适配器取；网页版没有代理/全屏，照旧不显示。
  const fullscreen = desktopShell()?.fullscreen ?? stageShell()?.fullscreen
  if (fullscreen) renderFullscreenSettings(ui, section, fullscreen)

  const proxy = desktopShell()?.proxy ?? stageShell()?.proxy
  if (proxy) renderProxySettings(ui, section, proxy)

  // 日志：猪出问题时导出这一份，里面记着做了什么、哪一步失败了。
  const logs = section(ui, '日志', '遇到问题导出这一份，里面有版本、动作和报错')
  const exportButton = button('dp-mini', { 'data-export-logs': 'true' }, function () { runExport(ui, exportButton) })
  exportButton.textContent = '📄 导出'
  logs.head.appendChild(exportButton)
  if (exporting) exportButton.disabled = true
}

/** 导出期间按钮不再响应，免得点出好几份。 */
let exporting = false

function runExport(ui, exportButton) {
  if (exporting) return
  exporting = true
  exportButton.disabled = true
  exportButton.textContent = '导出中…'
  exportLogs().then(function (result) {
    exporting = false
    if (result.canceled === true) ui.renderContent()
    else if (result.ok === true) ui.showBubble(result.downloaded === true ? '日志已下载' : '日志已保存', 3200)
    else ui.showBubble('日志没导出：' + str(result.reason, '未知原因'), 4000)
    if (typeof ui.renderContent === 'function') ui.renderContent()
  }).catch(function (error) {
    exporting = false
    ui.showBubble('日志没导出：' + (error instanceof Error ? error.message : String(error)), 4000)
    ui.renderContent()
  })
}
