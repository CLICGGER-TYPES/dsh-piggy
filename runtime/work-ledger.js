// @ts-check
/** 游戏状态与工作收据一起提交；失败事务恢复前不接受下一次游戏操作。 */
import { mkdirSync, readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { feed, settleAchievements } from '../src/host/core.js'
import { writeStateFile } from '../store/state-file.js'
import { readWorkJson, removeWorkFile, syncDirectory, writeWorkJson } from './work-files.js'
import { WORK_EVENT_WINDOW_MS, WORK_RECEIPT_LIMIT, WORK_RECEIPT_MAX_BYTES, validateWorkEvent, workError, workEventKey } from './work-events.js'

const RECEIPT_LIMIT = WORK_RECEIPT_LIMIT
const canonical = value => {
  if (Array.isArray(value)) return value.map(canonical)
  if (!value || typeof value !== 'object') return value
  return Object.fromEntries(Object.keys(value).sort().map(key => [key, canonical(value[key])]))
}
const identity = value => JSON.stringify(canonical(value))
const receiptEnvelopeBytes = Buffer.byteLength('{"version":1,"receipts":[]}')
const receiptFileBytes = (count, payload) => receiptEnvelopeBytes + payload + Math.max(0, count - 1)

function savedState(path) {
  try { return JSON.parse(readFileSync(path, 'utf8')) }
  catch (error) { if (error?.code === 'ENOENT') return null; throw error }
}

function validateReceipt(receipt) {
  const { disposition, ...event } = receipt
  validateWorkEvent(event)
  if (!['applied', 'ignored'].includes(disposition)) throw new Error('invalid work receipt; evidence preserved')
}

export function openWorkLedger({ directory, statePath, now = Date.now }) {
  mkdirSync(directory, { recursive: true, mode: 0o700 })
  const receiptPath = join(directory, 'receipts.json')
  const walPath = join(directory, 'transaction.json')
  let receipts = new Map()
  let receiptsPayloadBytes = 0
  const saved = readWorkJson(receiptPath)
  if (saved !== null) {
    if (saved.version !== 1 || !Array.isArray(saved.receipts) || saved.receipts.length > RECEIPT_LIMIT) {
      throw new Error('invalid work receipts; evidence preserved')
    }
    for (const receipt of saved.receipts) {
      validateReceipt(receipt)
      const key = workEventKey(receipt)
      if (receipts.has(key)) throw new Error('duplicate work receipt; evidence preserved')
      receipts.set(key, receipt)
      receiptsPayloadBytes += Buffer.byteLength(JSON.stringify(receipt))
    }
    if (receiptFileBytes(receipts.size, receiptsPayloadBytes) > WORK_RECEIPT_MAX_BYTES) throw new Error('work receipt file exceeds capacity; evidence preserved')
  }
  let pending = readWorkJson(walPath)
  if (pending !== null) {
    const isState = state => state === null || (typeof state === 'object' && !Array.isArray(state))
    if (pending.version === 1) {
      if (Object.keys(pending).sort().join(',') !== 'beforeState,nextState,receipt,statePath,version' ||
          pending.statePath !== resolve(statePath) ||
          !isState(pending.beforeState) || !isState(pending.nextState)) {
        throw new Error('invalid work transaction; evidence preserved')
      }
      validateReceipt(pending.receipt)
    } else if (pending.version === 2) {
      if (Object.keys(pending).sort().join(',') !== 'beforeState,nextState,receipts,statePath,version' ||
          pending.statePath !== resolve(statePath) ||
          !isState(pending.beforeState) || !isState(pending.nextState) ||
          !Array.isArray(pending.receipts) || pending.receipts.length === 0) {
        throw new Error('invalid work transaction; evidence preserved')
      }
      for (const receipt of pending.receipts) validateReceipt(receipt)
    } else {
      throw new Error('invalid work transaction; evidence preserved')
    }
  }

  function pruneInMemory(nowMs) {
    const cutoff = nowMs - WORK_EVENT_WINDOW_MS
    for (const [key, receipt] of receipts) {
      if (receipt.at < cutoff) {
        receipts.delete(key)
        receiptsPayloadBytes -= Buffer.byteLength(JSON.stringify(receipt))
      }
    }
  }

  function finish(store) {
    if (pending === null) return
    const pendingReceipts = pending.version === 2 ? pending.receipts : [pending.receipt]
    const next = new Map(receipts)
    let nextPayloadBytes = receiptsPayloadBytes
    for (const receipt of pendingReceipts) {
      const key = workEventKey(receipt)
      const existing = next.get(key)
      if (existing && identity(existing) !== identity(receipt)) throw new Error('work receipt conflict; evidence preserved')
      if (!existing) {
        next.set(key, receipt)
        nextPayloadBytes += Buffer.byteLength(JSON.stringify(receipt))
      }
    }
    if (next.size > RECEIPT_LIMIT || receiptFileBytes(next.size, nextPayloadBytes) > WORK_RECEIPT_MAX_BYTES) {
      throw new Error('work receipt capacity exceeded; transaction preserved')
    }
    const disk = identity(savedState(statePath))
    const before = identity(pending.beforeState)
    const after = identity(pending.nextState)
    if (disk !== before && disk !== after) throw new Error('work state conflict; evidence preserved')
    if (store && ![before, after].includes(identity(store.state))) {
      throw new Error('work memory conflict; evidence preserved')
    }
    // 发布后的目录同步可能失败；恢复时先持久化 WAL，再写游戏状态。
    syncDirectory(directory)
    if (disk === before && pending.nextState !== null) {
      writeStateFile(statePath, pending.nextState)
    }
    // 上一次状态 rename 后的目录同步也可能失败，已是 nextState 时仍需补同步。
    syncDirectory(dirname(statePath))
    // flush 已撤下旧状态的节流计时器；安装不能再安排一次旧快照写盘。
    if (store) store.installCommittedState(structuredClone(pending.nextState))
    if (next.size !== receipts.size) {
      const value = { version: 1, receipts: [...next.values()] }
      writeWorkJson(receiptPath, value)
      receipts = next
      receiptsPayloadBytes = nextPayloadBytes
    }
    removeWorkFile(walPath)
    pending = null
  }

  // 恢复早于 Store 打开，不让旧内存状态覆盖已提交存档。
  finish(null)

  function receive(store, event) {
    const nowMs = now()
    validateWorkEvent(event, nowMs)
    finish(store)
    const existing = receipts.get(workEventKey(event))
    if (existing) {
      if (existing.at !== event.at || existing.type !== event.type) throw workError('work event id conflict', 409)
      return { ok: true, status: 'duplicate', disposition: existing.disposition }
    }
    pruneInMemory(nowMs)
    if (receipts.size >= RECEIPT_LIMIT) throw workError('work receipt capacity reached', 429)
    const disposition = store.state === null || store.state.dead ? 'ignored' : 'applied'
    const receipt = { ...event, disposition }
    const receiptBytes = Buffer.byteLength(JSON.stringify(receipt))
    const commas = Math.max(0, receipts.size) // one new entry adds a comma when any entry exists
    if (receiptFileBytes(receipts.size, receiptsPayloadBytes) + receiptBytes + commas > WORK_RECEIPT_MAX_BYTES) {
      throw workError('work receipt file capacity reached', 429)
    }
    // 保存完整内存基线，让 WAL 的 beforeState 与当前 Store 一致。
    store.flush(true)
    syncDirectory(dirname(statePath))
    const beforeState = savedState(statePath)
    const nextState = structuredClone(store.state)
    const committedDisposition = nextState === null || nextState.dead ? 'ignored' : 'applied'
    if (nextState !== null) { feed(nextState, event.type, nowMs); settleAchievements(nextState, nowMs) }
    const committedReceipt = { ...event, disposition: committedDisposition }
    const wal = { version: 1, statePath: resolve(statePath), beforeState, nextState, receipt: committedReceipt }
    writeWorkJson(walPath, wal, () => { pending = wal })
    finish(store)
    return { ok: true, status: 'applied', disposition: committedDisposition }
  }

  function receiveBatch(store, events) {
    if (!Array.isArray(events) || events.length === 0) throw workError('invalid work event batch')
    const nowMs = now()
    finish(store)
    pruneInMemory(nowMs)
    let remaining = Math.max(0, RECEIPT_LIMIT - receipts.size)
    let remainingBytes = WORK_RECEIPT_MAX_BYTES - receiptFileBytes(receipts.size, receiptsPayloadBytes)
    const results = new Array(events.length)
    const toApply = []
    const seenInBatch = new Map()
    const dupInBatch = []

    for (let index = 0; index < events.length; index++) {
      const raw = events[index]
      const rawId = raw && typeof raw === 'object' && typeof raw.id === 'string' ? raw.id : ''
      try {
        validateWorkEvent(raw, nowMs)
      } catch (error) {
        results[index] = {
          ok: false,
          ...(rawId ? { id: rawId } : {}),
          status: /** @type {any} */ (error)?.status ?? 400,
          reason: error instanceof Error ? error.message : 'invalid work event',
        }
        continue
      }
      const key = workEventKey(raw)
      const existing = receipts.get(key)
      if (existing) {
        if (existing.at !== raw.at || existing.type !== raw.type) {
          results[index] = { ok: false, id: raw.id, status: 409, reason: 'work event id conflict' }
        } else {
          results[index] = { ok: true, id: raw.id, status: 'duplicate', disposition: existing.disposition }
        }
        continue
      }
      const prior = seenInBatch.get(key)
      if (prior) {
        if (prior.at !== raw.at || prior.type !== raw.type) {
          results[index] = { ok: false, id: raw.id, status: 409, reason: 'work event id conflict' }
        } else {
          dupInBatch.push({ index, key })
        }
        continue
      }
      if (remaining <= 0) {
        results[index] = { ok: false, id: raw.id, status: 429, reason: 'work receipt capacity reached' }
        continue
      }
      const candidate = { ...raw, disposition: 'applied' }
      const candidateBytes = Buffer.byteLength(JSON.stringify(candidate)) + 1
      if (candidateBytes > remainingBytes) {
        results[index] = { ok: false, id: raw.id, status: 429, reason: 'work receipt file capacity reached' }
        continue
      }
      remaining -= 1
      remainingBytes -= candidateBytes
      seenInBatch.set(key, raw)
      toApply.push({ index, event: raw, key })
    }

    if (toApply.length === 0) return { ok: true, results, appliedCount: 0 }

    store.flush(true)
    syncDirectory(dirname(statePath))
    const beforeState = savedState(statePath)
    const nextState = structuredClone(store.state)
    const dispositions = new Map()
    const batchReceipts = []
    for (const item of toApply) {
      const disposition = nextState === null || nextState.dead ? 'ignored' : 'applied'
      if (nextState !== null) {
        feed(nextState, item.event.type, nowMs)
        settleAchievements(nextState, nowMs)
      }
      dispositions.set(item.key, disposition)
      batchReceipts.push({ ...item.event, disposition })
    }
    const wal = batchReceipts.length === 1
      ? { version: 1, statePath: resolve(statePath), beforeState, nextState, receipt: batchReceipts[0] }
      : { version: 2, statePath: resolve(statePath), beforeState, nextState, receipts: batchReceipts }
    writeWorkJson(walPath, wal, () => { pending = wal })
    finish(store)

    for (const item of toApply) {
      results[item.index] = { ok: true, id: item.event.id, status: 'applied', disposition: dispositions.get(item.key) }
    }
    for (const dup of dupInBatch) {
      results[dup.index] = { ok: true, id: events[dup.index].id, status: 'duplicate', disposition: dispositions.get(dup.key) }
    }
    return { ok: true, results, appliedCount: toApply.length }
  }

  return { receive, receiveBatch, finish }
}
