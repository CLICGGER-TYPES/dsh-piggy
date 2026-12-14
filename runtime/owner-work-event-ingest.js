// @ts-check
/** Owner work event 的接入：在 owner 事务里结算，再用 WAL + document CAS 提交收据。 */
import { feed, settleAchievements } from '../src/host/core.js'
import { serializeOwnerDocument } from '../store/owner-document.js'
import { writeOwnerDocumentFile } from './owner-document-file.js'
import { sha256 } from './owner-runtime-json.js'
import { SESSION_BOUNDARY, SessionBoundaryError } from './session-context.js'
import { WORK_RECEIPT_LIMIT, WORK_RECEIPT_MAX_BYTES, validateWorkEvent, workError, workEventKey } from './work-events.js'
import { removeWorkFile, writeWorkJson } from './work-files.js'

/**
 * @param {{
 *   state:import('./owner-runtime-state.js').OwnerRuntimeState,
 *   guards:{assertAccepting:()=>void},
 *   now:()=>number,
 *   ownerDocumentPath:string,
 *   walPath:string,
 *   ledger:{
 *     recover:()=>void,
 *     findEvent:(ownerId:string,pigId:string,event:any)=>any,
 *     pruneTo:(nowMs:number)=>void,
 *     assertCapacity:(additional?:number, additionalPayloadBytes?:number)=>void,
 *     remainingCapacity?:()=>number,
 *     remainingBytes?:()=>number,
 *     writeEventReceipt:(receipt:any)=>void,
 *     writeEventReceipts?:(receipts:any[])=>void,
 *     sources:()=>any[],
 *   },
 *   persistence:{
 *     withOwnerWorkLock:(action:()=>any)=>any,
 *     inspectCurrent:()=>{revision:string},
 *     snapshotDocument:()=>import('../store/owner-document.js').OwnerDocument,
 *   },
 *   selectTargetSession:(binding?:unknown)=>any,
 *   onStateChanged?:()=>void,
 * }} deps
 */
export function createOwnerWorkEventIngest(deps) {
  const { state, guards, now, ownerDocumentPath, walPath, ledger, persistence, selectTargetSession, onStateChanged } = deps

  /** @param {any} event @param {unknown} [binding] */
  function acceptWorkEvent(event, binding) {
    guards.assertAccepting()
    const entry = selectTargetSession(binding)
    const nowMs = now()
    validateWorkEvent(event, nowMs)
    const owner = /** @type {import('../store/owner-resources.js').OwnerAuthority} */ (state.owner)
    return persistence.withOwnerWorkLock(() => {
      try { ledger.recover() } catch (error) { state.fault = error; throw error }
      const current = persistence.inspectCurrent()
      if (current.revision !== state.revision) {
        const error = new SessionBoundaryError(SESSION_BOUNDARY.SOURCE_CHANGED, 'owner document revision changed; reopen this runtime before receiving work')
        state.fault = error
        throw error
      }
      const existing = /** @type {{at:number,type:string,disposition:'applied'|'ignored'}|undefined} */ (
        ledger.findEvent(state.ownerId, entry.pigId, event))
      if (existing !== undefined) {
        if (existing.at !== event.at || existing.type !== event.type) throw workError('work event id conflict', 409)
        return { ok: true, status: 'duplicate', disposition: existing.disposition }
      }
      ledger.pruneTo(nowMs)
      const capacityReceipt = { ...event, ownerId: state.ownerId, pigId: entry.pigId, disposition: 'applied' }
      ledger.assertCapacity(1, Buffer.byteLength(JSON.stringify(capacityReceipt)))
      const beforeDocument = persistence.snapshotDocument()
      const beforeRevision = state.revision
      /** @type {'applied'|'ignored'} */
      let disposition = 'ignored'
      /** @type {unknown} */
      let postCommitError = null
      try {
        owner.transact(entry.target, live => {
          if (live.dead !== true) {
            feed(live, event.type, nowMs)
            settleAchievements(live, nowMs)
            disposition = 'applied'
          }
          return { ok: true }
        }, {
          afterSuccess: () => {
            const nextDocument = persistence.snapshotDocument()
            const nextText = serializeOwnerDocument(nextDocument)
            const nextRevision = sha256(nextText)
            const receipt = { ...event, ownerId: state.ownerId, pigId: entry.pigId, disposition }
            const wal = {
              version: 1,
              ownerId: state.ownerId,
              pigId: entry.pigId,
              sessionId: entry.session.id,
              generation: entry.session.generation,
              event: { ...event },
              receipt,
              beforeRevision,
              nextRevision,
              beforeDocument,
              nextDocument,
            }
            writeWorkJson(walPath, wal)
            try {
              if (nextRevision !== beforeRevision) {
                const written = writeOwnerDocumentFile({ filePath: ownerDocumentPath, document: nextDocument, expectedRevision: beforeRevision })
                state.revision = written.revision
              }
            } catch (error) {
              state.fault = error
              throw error
            }
            try {
              ledger.writeEventReceipt(receipt)
              removeWorkFile(walPath)
            } catch (error) {
              state.fault = error
              postCommitError = error
            }
          },
        })
      } catch (error) {
        state.fault = error
        throw error
      }
      if (postCommitError !== null) throw postCommitError
      state.epoch += 1
      onStateChanged?.()
      return { ok: true, status: 'applied', disposition }
    })
  }

  /**
   * 批量接入工作事件：整批共用一次锁、一次主存档 CAS 和一次收据写盘，
   * 消除大量补发时的 O(N^2) 写放大，同时按输入顺序逐条返回确切结果。
   * @param {any[]} events
   * @param {unknown} [binding]
   */
  function acceptWorkEvents(events, binding) {
    guards.assertAccepting()
    if (!Array.isArray(events) || events.length === 0) throw workError('invalid work event batch')
    const entry = selectTargetSession(binding)
    const nowMs = now()
    const owner = /** @type {import('../store/owner-resources.js').OwnerAuthority} */ (state.owner)
    return persistence.withOwnerWorkLock(() => {
      try { ledger.recover() } catch (error) { state.fault = error; throw error }
      const current = persistence.inspectCurrent()
      if (current.revision !== state.revision) {
        const error = new SessionBoundaryError(SESSION_BOUNDARY.SOURCE_CHANGED, 'owner document revision changed; reopen this runtime before receiving work')
        state.fault = error
        throw error
      }
      ledger.pruneTo(nowMs)
      let remaining = ledger.remainingCapacity ? ledger.remainingCapacity() : WORK_RECEIPT_LIMIT
      let remainingBytes = ledger.remainingBytes ? ledger.remainingBytes() : WORK_RECEIPT_MAX_BYTES
      /** @type {Array<Record<string, any>>} */
      const results = new Array(events.length)
      /** @type {Array<{index:number, event:any, key:string}>} */
      const toApply = []
      /** @type {Map<string, {event:any, index:number}>} */
      const seenInBatch = new Map()
      /** @type {Array<{index:number, key:string}>} */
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
        const existing = /** @type {{at:number,type:string,disposition:'applied'|'ignored'}|undefined} */ (
          ledger.findEvent(state.ownerId, entry.pigId, raw))
        if (existing !== undefined) {
          if (existing.at !== raw.at || existing.type !== raw.type) {
            results[index] = { ok: false, id: raw.id, status: 409, reason: 'work event id conflict' }
          } else {
            results[index] = { ok: true, id: raw.id, status: 'duplicate', disposition: existing.disposition }
          }
          continue
        }
        const key = workEventKey(raw)
        const prior = seenInBatch.get(key)
        if (prior !== undefined) {
          if (prior.event.at !== raw.at || prior.event.type !== raw.type) {
            results[index] = { ok: false, id: raw.id, status: 409, reason: 'work event id conflict' }
          } else {
            dupInBatch.push({ index, key })
          }
          continue
        }
        if (remaining <= 0) {
          results[index] = { ok: false, id: raw.id, status: 429, reason: 'owner work receipt capacity reached' }
          continue
        }
        const capacityReceipt = { ...raw, ownerId: state.ownerId, pigId: entry.pigId, disposition: 'applied' }
        const receiptBytes = Buffer.byteLength(JSON.stringify(capacityReceipt)) + 1 // reserve a comma conservatively
        if (receiptBytes > remainingBytes) {
          results[index] = { ok: false, id: raw.id, status: 429, reason: 'owner work receipt file capacity reached' }
          continue
        }
        remaining -= 1
        remainingBytes -= receiptBytes
        seenInBatch.set(key, { event: raw, index })
        toApply.push({ index, event: raw, key })
      }

      if (toApply.length === 0) {
        return { ok: true, results }
      }

      const beforeDocument = persistence.snapshotDocument()
      const beforeRevision = state.revision
      /** @type {Map<string, 'applied'|'ignored'>} */
      const dispositions = new Map()
      /** @type {unknown} */
      let postCommitError = null
      try {
        owner.transact(entry.target, live => {
          for (const item of toApply) {
            /** @type {'applied'|'ignored'} */
            let disposition = 'ignored'
            if (live.dead !== true) {
              feed(live, item.event.type, nowMs)
              settleAchievements(live, nowMs)
              disposition = 'applied'
            }
            dispositions.set(item.key, disposition)
          }
          return { ok: true }
        }, {
          afterSuccess: () => {
            const nextDocument = persistence.snapshotDocument()
            const nextText = serializeOwnerDocument(nextDocument)
            const nextRevision = sha256(nextText)
            const batchEvents = toApply.map(item => ({ ...item.event }))
            const batchReceipts = toApply.map(item => ({
              ...item.event,
              ownerId: state.ownerId,
              pigId: entry.pigId,
              disposition: dispositions.get(item.key) ?? 'ignored',
            }))
            const wal = batchReceipts.length === 1
              ? {
                  version: 1,
                  ownerId: state.ownerId,
                  pigId: entry.pigId,
                  sessionId: entry.session.id,
                  generation: entry.session.generation,
                  event: batchEvents[0],
                  receipt: batchReceipts[0],
                  beforeRevision,
                  nextRevision,
                  beforeDocument,
                  nextDocument,
                }
              : {
                  version: 2,
                  ownerId: state.ownerId,
                  pigId: entry.pigId,
                  sessionId: entry.session.id,
                  generation: entry.session.generation,
                  events: batchEvents,
                  receipts: batchReceipts,
                  beforeRevision,
                  nextRevision,
                  beforeDocument,
                  nextDocument,
                }
            writeWorkJson(walPath, wal)
            try {
              if (nextRevision !== beforeRevision) {
                const written = writeOwnerDocumentFile({ filePath: ownerDocumentPath, document: nextDocument, expectedRevision: beforeRevision })
                state.revision = written.revision
              }
            } catch (error) {
              state.fault = error
              throw error
            }
            try {
              if (ledger.writeEventReceipts) ledger.writeEventReceipts(batchReceipts)
              else for (const receipt of batchReceipts) ledger.writeEventReceipt(receipt)
              removeWorkFile(walPath)
            } catch (error) {
              state.fault = error
              postCommitError = error
            }
          },
        })
      } catch (error) {
        state.fault = error
        throw error
      }
      if (postCommitError !== null) throw postCommitError

      for (const item of toApply) {
        results[item.index] = {
          ok: true,
          id: item.event.id,
          status: 'applied',
          disposition: dispositions.get(item.key) ?? 'ignored',
        }
      }
      for (const dup of dupInBatch) {
        results[dup.index] = {
          ok: true,
          id: events[dup.index].id,
          status: 'duplicate',
          disposition: dispositions.get(dup.key) ?? 'ignored',
        }
      }
      state.epoch += 1
      onStateChanged?.()
      return { ok: true, results }
    })
  }

  return { acceptWorkEvent, acceptWorkEvents, sources: ledger.sources }
}
