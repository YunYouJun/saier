export const SAIER_CLOUD_FALLBACK_MAX_BYTES = 200 * 1024 * 1024

export function resolveCloudFileMaxBytes(
  singleFileLimitBytes?: number | null,
  configuredMaxBytes?: unknown,
): number {
  if (typeof singleFileLimitBytes === 'number' && Number.isFinite(singleFileLimitBytes) && singleFileLimitBytes > 0)
    return Math.round(singleFileLimitBytes)

  if (typeof configuredMaxBytes === 'number' && Number.isFinite(configuredMaxBytes) && configuredMaxBytes > 0)
    return Math.round(configuredMaxBytes)

  return SAIER_CLOUD_FALLBACK_MAX_BYTES
}

export interface OwnedCloudProjectCandidate {
  app: string
  contentType: string
  format: string
  userId: string
  size: number
  reservationId?: string
}

export function isOwnedSaierProjectFile(
  file: OwnedCloudProjectCandidate,
  expectedUserId: string,
  expectedFormat: string,
): boolean {
  return file.app === 'saier'
    && file.contentType === 'application/json'
    && file.format === expectedFormat
    && file.userId === expectedUserId
    && Number.isFinite(file.size)
    && file.size >= 0
    && Boolean(file.reservationId)
}
