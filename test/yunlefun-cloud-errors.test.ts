import { describe, expect, it } from 'vitest'
import {
  isYunlefunQuotaExceededMessage,
  isYunlefunStorageUnavailableMessage,
  normalizeYunlefunCloudErrorMessage,
} from '../site/app/utils/yunlefunCloudErrors'

function wrappedCloudError(message: string): Error {
  return new Error(JSON.stringify({
    code: 'OPERATION_FAIL',
    message: `Error: ${message}\n    at requestStorageApi (storage.ts:42:11)`,
  }))
}

describe('yunlefun cloud error helpers', () => {
  it('keeps transient quota sync conflicts out of quota-exceeded errors', () => {
    const message = normalizeYunlefunCloudErrorMessage(
      wrappedCloudError('同步云空间配额并发冲突，请重试'),
    )

    expect(message).toBe('同步云空间配额并发冲突，请重试')
    expect(isYunlefunQuotaExceededMessage(message)).toBe(false)
    expect(isYunlefunStorageUnavailableMessage(message)).toBe(false)
  })

  it('keeps missing storage API actions as backend errors, not storage errors', () => {
    const message = normalizeYunlefunCloudErrorMessage(
      wrappedCloudError('未知 action: listStorageFiles'),
    )

    expect(message).toBe('未知 action: listStorageFiles')
    expect(isYunlefunQuotaExceededMessage(message)).toBe(false)
    expect(isYunlefunStorageUnavailableMessage(message)).toBe(false)
  })

  it('still recognizes real quota and storage failures', () => {
    expect(isYunlefunQuotaExceededMessage('配额不足，无法上传')).toBe(true)
    expect(isYunlefunQuotaExceededMessage('quota exceeded')).toBe(true)

    expect(isYunlefunStorageUnavailableMessage('storage_unavailable')).toBe(true)
    expect(isYunlefunStorageUnavailableMessage('Cloud storage service temporarily unavailable')).toBe(true)
    expect(isYunlefunStorageUnavailableMessage('文件上传失败，请稍后重试')).toBe(true)
  })
})
