import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { callRoomsApi, normalizeRoomsApiEndpoint, resolveRoomRemoteFileUrl } from '../site/app/utils/roomsApi'

const rootDir = resolve(dirname(fileURLToPath(import.meta.url)), '..')

function readSiteFile(relativePath: string): string {
  return readFileSync(resolve(rootDir, relativePath), 'utf8')
}

describe('rooms HTTP Bearer API helper', () => {
  it('validates endpoint URLs safely', () => {
    expect(normalizeRoomsApiEndpoint()).toBeNull()
    expect(normalizeRoomsApiEndpoint('   ')).toBeNull()
    expect(normalizeRoomsApiEndpoint('https://api.yunle.fun/rooms')).toBe('https://api.yunle.fun/rooms')
    expect(normalizeRoomsApiEndpoint('http://localhost:8787/rooms')).toBe('http://localhost:8787/rooms')
    expect(normalizeRoomsApiEndpoint('http://127.0.0.1:8787/rooms')).toBe('http://127.0.0.1:8787/rooms')
    expect(() => normalizeRoomsApiEndpoint('http://api.yunle.fun/rooms')).toThrow('backend_unavailable')
    expect(() => normalizeRoomsApiEndpoint('https://user:pass@api.yunle.fun/rooms')).toThrow('backend_unavailable')
    expect(() => normalizeRoomsApiEndpoint('https://api.yunle.fun/rooms#frag')).toThrow('backend_unavailable')
  })

  it('sends Bearer token JSON requests, unwraps result, and maps HTTP status failures', async () => {
    await expect(callRoomsApi({
      action: 'joinRoom',
      endpoint: '',
      getAccessToken: async () => 'token',
    })).rejects.toThrow('backend_unavailable')

    await expect(callRoomsApi({
      action: 'joinRoom',
      endpoint: 'https://api.yunle.fun/rooms',
      getAccessToken: async () => '',
    })).rejects.toThrow('not_authenticated')

    const requests: Array<{ url: string, init?: RequestInit }> = []
    const okResult = await callRoomsApi({
      action: 'joinRoom',
      data: { roomId: 'room-1' },
      endpoint: 'https://api.yunle.fun/rooms',
      getAccessToken: async () => 'access-123',
      fetcher: (async (input: string | URL | Request, init?: RequestInit) => {
        requests.push({ url: String(input), init })
        return Response.json({ result: { ok: true, roomId: 'room-1' } })
      }) as typeof fetch,
    })

    expect(okResult).toEqual({ ok: true, roomId: 'room-1' })
    expect(requests[0]?.url).toBe('https://api.yunle.fun/rooms')
    expect(requests[0]?.init?.credentials).toBe('omit')
    expect(requests[0]?.init?.redirect).toBe('error')
    expect(requests[0]?.init?.headers).toMatchObject({
      'Authorization': 'Bearer access-123',
      'Content-Type': 'application/json',
    })
    expect(JSON.parse(String(requests[0]?.init?.body))).toEqual({
      action: 'joinRoom',
      roomId: 'room-1',
    })

    const errorCases: Array<[number, string]> = [
      [401, 'not_authenticated'],
      [403, 'forbidden'],
      [404, 'room_not_found'],
      [409, 'revision_conflict'],
      [413, 'too_large'],
      [502, 'backend_unavailable'],
    ]
    for (const [status, expectedCode] of errorCases) {
      await expect(callRoomsApi({
        action: 'joinRoom',
        endpoint: 'https://api.yunle.fun/rooms',
        getAccessToken: async () => 'access-123',
        fetcher: (async () => new Response('error', { status })) as typeof fetch,
      })).rejects.toThrow(expectedCode)
    }
  })

  it('resolves direct https URLs and RPC activity file URLs while rejecting insecure URLs', async () => {
    const direct = await resolveRoomRemoteFileUrl('https://cdn.yunle.fun/remix/a.png', async () => {
      throw new Error('should not be called')
    })
    expect(direct).toBe('https://cdn.yunle.fun/remix/a.png')

    await expect(resolveRoomRemoteFileUrl('http://cdn.yunle.fun/remix/a.png', async () => ({ url: 'http://cdn.yunle.fun/remix/a.png' })))
      .rejects
      .toThrow('download_failed')

    const resolved = await resolveRoomRemoteFileUrl('file-123', async (action, data) => {
      expect(action).toBe('resolveActivityFileUrl')
      expect(data).toEqual({ fileId: 'file-123' })
      return { downloadUrl: 'https://cdn.yunle.fun/signed/file-123.png' }
    })
    expect(resolved).toBe('https://cdn.yunle.fun/signed/file-123.png')
  })

  it('keeps site runtime free of CloudBase room/auth stubs', () => {
    const files = [
      'site/nuxt.config.ts',
      'site/app/composables/useYunlefunAuth.ts',
      'site/app/composables/useYunlefunCloudRooms.ts',
      'site/app/composables/useYunlefunRoomActivities.ts',
    ]
    const forbidden = ['callFunction', 'getCloudbaseApp', 'yunlefunCloudbaseEnv', 'saier-room-api', 'saierCloudRoomApiFunctionName']
    for (const file of files) {
      const content = readSiteFile(file)
      for (const token of forbidden)
        expect(content, `${file} should not contain ${token}`).not.toContain(token)
    }
  })
})
