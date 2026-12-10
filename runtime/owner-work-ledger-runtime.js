// @ts-check
/** Owner document 的工作收据与单文件 WAL：落盘、去重窗口和崩溃恢复都在这里。 */
import { lstatSync } from 'node:fs'
import { serializeOwnerDocument, validateOwnerDocument } from '../store/owner-document.js'
import { writeOwnerDocumentFile } from './owner-document-file.js'
import { isRecord, sha256, stableText } from './owner-runtime-json.js'
import { inspectCurrentOwnerDocument } from './owner-runtime-state.js'
import { WORK_EVENT_WINDOW_MS, WORK_RECEIPT_LIMIT, validateWorkEvent, workError } from './work-events.js'
import { summarizeWorkSources } from './work-ledger-summary.js'
import { readWorkJson, removeWorkFile, writeWorkJson } from './work-files.js'

const RECEIPT_LIMIT = WORK_RECEIPT_LIMIT

/** @param {string} ownerId @param {string} pigId @param {{source:string,id:string}} event */
function receiptKey(ownerId, pigId, event) {
  return JSON.stringify([ownerId, pigId, event.source, event.id])
}

/** @param {string} filePath @returns {string} */
function fileStamp(filePath) {
  try {
    const stat = lstatSync(filePath)
    if (!stat.isFile() || stat.isSymbolicLink()) throw new Error('work file must be a real file')
    return `${stat.dev}:${stat.ino}:${stat.size}:${stat.mtimeMs}:${stat.ctimeMs}`
  } catch (error) {
    if (/** @type {any} */ (error)?.code === 'ENOENT') return 'missing'
    throw error
  }
}

/** @typedef {{version:1,source:string,id:string,type:string,at:number,ownerId:string,pigId:string,disposition:'applied'|'ignored'}} OwnerWorkReceipt */

/** @param {unknown} value @param {string} label */
function assertReceipt(value, label = 'owner work receipt') {
  if (!isRecord(value) || Object.keys(value).sort().join(',') !== 'at,disposition,id,ownerId,pigId,source,type,version' ||
      typeof value.ownerId !== 'string' || typeof value.pigId !== 'string' ||
      (value.disposition !== 'applied' && value.disposition !== 'ignored')) {
    throw new Error(`${label} is invalid; evidence preserved`)
  }
  const event = { version: value.version, source: value.source, id: value.id, type: value.type, at: value.at }
  try { validateWorkEvent(event) } catch { throw new Error(`${label} is invalid; evidence preserved`) }
  return /** @type {OwnerWorkReceipt} */ ({ ...event, ownerId: value.ownerId, pigId: value.pigId, disposition: value.disposition })
}

/** @param {unknown} value @returns {Map<string, OwnerWorkReceipt>} */
function loadReceipts(value) {
  const receipts = new Map()
  if (value === null) return receipts
  if (!isRecord(value) || Object.keys(value).sort().join(',') !== 'receipts,version' || value.version !== 2 ||
      !Array.isArray(value.receipts) || value.receipts.length > RECEIPT_LIMIT) {
    throw new Error('owner work receipts are invalid; evidence preserved')
  }
  for (const raw of value.receipts) {
    const receipt = assertReceipt(raw)
    const key = receiptKey(receipt.ownerId, receipt.pigId, receipt)
    if (receipts.has(key)) throw new Error('duplicate owner work receipt; evidence preserved')
    receipts.set(key, receipt)
  }
  return receipts
}

/** @param {Record<string, any>} pending @param {string} ownerId */
function parsePendingWal(pending, ownerId) {
  if (pending.version === 1) {
    const required = ['beforeDocument', 'beforeRevision', 'event', 'generation', 'nextDocument', 'nextRevision', 'ownerId', 'pigId', 'receipt', 'sessionId', 'version']
    if (Object.keys(pending).sort().join(',') !== required.sort().join(',') ||
        pending.ownerId !== ownerId || typeof pending.pigId !== 'string' ||
        typeof pending.sessionId !== 'string' || !Number.isSafeInteger(pending.generation) ||
        typeof pending.beforeRevision !== 'string' || typeof pending.nextRevision !== 'string') {
      throw new Error('owner work transaction is invalid; evidence preserved')
    }
    const before = validateOwnerDocument(pending.beforeDocument)
    const next = validateOwnerDocument(pending.nextDocument)
    const receipt = assertReceipt(pending.receipt, 'owner work transaction receipt')
    const eventValue = pending.event
    if (!isRecord(eventValue) || Object.keys(eventValue).sort().join(',') !== 'at,id,source,type,version') {
      throw new Error('owner work transaction event is invalid; evidence preserved')
    }
    const event = { version: eventValue.version, source: eventValue.source, id: eventValue.id, type: eventValue.type, at: eventValue.at }
    try { validateWorkEvent(event) } catch { throw new Error('owner work transaction event is invalid; evidence preserved') }
    if (receipt.ownerId !== ownerId || receipt.pigId !== pending.pigId ||
        receiptKey(ownerId, pending.pigId, event) !== receiptKey(receipt.ownerId, receipt.pigId, receipt) ||
        stableText(event) !== stableText({ version: receipt.version, source: receipt.source, id: receipt.id, type: receipt.type, at: receipt.at })) {
      throw new Error('owner work transaction target or revision mismatch; evidence preserved')
    }
    return { before, next, receipts: [receipt] }
  }
  if (pending.version === 2) {
    const required = ['beforeDocument', 'beforeRevision', 'events', 'generation', 'nextDocument', 'nextRevision', 'ownerId', 'pigId', 'receipts', 'sessionId', 'version']
    if (Object.keys(pending).sort().join(',') !== required.sort().join(',') ||
        pending.ownerId !== ownerId || typeof pending.pigId !== 'string' ||
        typeof pending.sessionId !== 'string' || !Number.isSafeInteger(pending.generation) ||
        typeof pending.beforeRevision !== 'string' || typeof pending.nextRevision !== 'string' ||
        !Array.isArray(pending.events) || !Array.isArray(pending.receipts) ||
        pending.events.length === 0 || pending.events.length !== pending.receipts.length) {
      throw new Error('owner work transaction is invalid; evidence preserved')
    }
    const before = validateOwnerDocument(pending.beforeDocument)
    const next = validateOwnerDocument(pending.nextDocument)
    /** @type {OwnerWorkReceipt[]} */
    const receipts = []
    for (let index = 0; index < pending.events.length; index++) {
      const eventValue = pending.events[index]
      if (!isRecord(eventValue) || Object.keys(eventValue).sort().join(',') !== 'at,id,source,type,version') {
        throw new Error('owner work transaction event is invalid; evidence preserved')
      }
      const event = { version: eventValue.version, source: eventValue.source, id: eventValue.id, type: eventValue.type, at: eventValue.at }
      try { validateWorkEvent(event) } catch { throw new Error('owner work transaction event is invalid; evidence preserved') }
      const receipt = assertReceipt(pending.receipts[index], 'owner work transaction receipt')
      if (receipt.ownerId !== ownerId || receipt.pigId !== pending.pigId ||
          receiptKey(ownerId, pending.pigId, event) !== receiptKey(receipt.ownerId, receipt.pigId, receipt) ||
          stableText(event) !== stableText({ version: receipt.version, source: receipt.source, id: receipt.id, type: receipt.type, at: receipt.at })) {
        throw new Error('owner work transaction target or revision mismatch; evidence preserved')
      }
      receipts.push(receipt)
    }
    return { before, next, receipts }
  }
  throw new Error('owner work transaction is invalid; evidence preserved')
}

/**
 * 收据和 WAL 只属于一个 owner document 路径；恢复时按记录中的 before/next
 * revision 决定补提交、回滚还是保留现场。
 * @param {{ownerDocumentPath:string, receiptPath:string, walPath:string, now:()=>number, getOwnerId:()=>string}} options
 */
export function createOwnerWorkLedger(options) {
  const { ownerDocumentPath, receiptPath, walPath, now, getOwnerId } = options
  /** @type {Map<string, OwnerWorkReceipt>} */
  let receipts = new Map()
  let loaded = false
  /** @type {string | null} */
  let receiptStamp = null

  /** @param {Map<string, OwnerWorkReceipt>} next */
  function writeReceiptSet(next) {
    if (next.size > RECEIPT_LIMIT) {
      let drop = next.size - RECEIPT_LIMIT
      for (const key of next.keys()) {
        if (drop-- <= 0) break
        next.delete(key)
      }
    }
    writeWorkJson(receiptPath, { version: 2, receipts: [...next.values()] })
    receipts = next
    receiptStamp = fileStamp(receiptPath)
    loaded = true
  }

  function recover() {
    const ownerId = getOwnerId()
    const walStamp = fileStamp(walPath)
    const currentReceiptStamp = fileStamp(receiptPath)
    if (loaded && walStamp === 'missing' && currentReceiptStamp === receiptStamp) {
      return
    }
    if (!loaded || currentReceiptStamp !== receiptStamp) {
      const saved = readWorkJson(receiptPath)
      receipts = loadReceipts(saved)
      receiptStamp = currentReceiptStamp
      loaded = true
    }
    if (walStamp === 'missing') return
    const pending = readWorkJson(walPath)
    if (pending === null) return
    if (!isRecord(pending)) throw new Error('owner work transaction is invalid; evidence preserved')
    const parsed = parsePendingWal(pending, ownerId)
    if (parsed.before.ownerId !== ownerId || parsed.next.ownerId !== ownerId ||
        !parsed.before.pigs.some(pig => pig.pigId === pending.pigId) || !parsed.next.pigs.some(pig => pig.pigId === pending.pigId) ||
        sha256(serializeOwnerDocument(parsed.before)) !== pending.beforeRevision ||
        sha256(serializeOwnerDocument(parsed.next)) !== pending.nextRevision) {
      throw new Error('owner work transaction target or revision mismatch; evidence preserved')
    }
    const current = inspectCurrentOwnerDocument(ownerDocumentPath)
    if (current.revision === pending.beforeRevision && pending.nextRevision !== pending.beforeRevision) {
      writeOwnerDocumentFile({ filePath: ownerDocumentPath, document: parsed.next, expectedRevision: pending.beforeRevision })
    } else if (current.revision !== pending.nextRevision && current.revision !== pending.beforeRevision) {
      throw new Error('owner work transaction conflicts with a newer document; evidence preserved')
    }
    let changed = false
    const nextReceipts = new Map(receipts)
    for (const receipt of parsed.receipts) {
      const key = receiptKey(receipt.ownerId, receipt.pigId, receipt)
      const existing = nextReceipts.get(key)
      if (existing !== undefined && stableText(existing) !== stableText(receipt)) {
        throw new Error('owner work receipt conflicts during recovery; evidence preserved')
      }
      if (existing === undefined) {
        nextReceipts.set(key, receipt)
        changed = true
      }
    }
    if (changed) writeReceiptSet(nextReceipts)
    removeWorkFile(walPath)
  }

  /**
   * @param {string} ownerId
   * @param {string} pigId
   * @param {{source:string,id:string}} event
   */
  function findEvent(ownerId, pigId, event) {
    return receipts.get(receiptKey(ownerId, pigId, event))
  }

  /**
   * 只在内存中移除 7 天窗口外收据，避免紧接写新收据前多刷一次整文件；
   * 新收据落盘时会把裁剪结果一次写入。
   * @param {number} nowMs
   */
  function pruneTo(nowMs) {
    const cutoff = nowMs - WORK_EVENT_WINDOW_MS
    for (const [key, receipt] of receipts) {
      if (receipt.at < cutoff) receipts.delete(key)
    }
  }

  /** @param {number} [additional] */
  function assertCapacity(additional = 1) {
    if (receipts.size + additional > RECEIPT_LIMIT) throw workError('owner work receipt capacity reached', 429)
  }

  /** @returns {number} */
  function remainingCapacity() {
    return Math.max(0, RECEIPT_LIMIT - receipts.size)
  }

  /** @param {OwnerWorkReceipt[]} entries */
  function writeEventReceipts(entries) {
    if (entries.length === 0) return
    const cutoff = now() - WORK_EVENT_WINDOW_MS
    const next = new Map()
    for (const [key, entry] of receipts) {
      if (entry.at >= cutoff) next.set(key, entry)
    }
    let added = 0
    for (const receipt of entries) {
      const key = receiptKey(receipt.ownerId, receipt.pigId, receipt)
      const existing = next.get(key)
      if (existing !== undefined) {
        if (existing.at !== receipt.at || existing.type !== receipt.type) throw workError('owner work event id conflict', 409)
        continue
      }
      if (next.size >= RECEIPT_LIMIT) throw workError('owner work receipt capacity reached', 429)
      next.set(key, receipt)
      added += 1
    }
    if (added > 0 || next.size !== receipts.size) writeReceiptSet(next)
  }

  /** @param {OwnerWorkReceipt} receipt */
  function writeEventReceipt(receipt) {
    writeEventReceipts([receipt])
  }

  function sources() {
    return summarizeWorkSources([...receipts.values()], { now: now() })
  }

  return { recover, findEvent, pruneTo, assertCapacity, remainingCapacity, writeEventReceipt, writeEventReceipts, sources }
}
