import { afterEach, describe, expect, it, vi } from 'vitest'
import { createApp, h, nextTick } from 'vue'
import { useSiteI18n } from '~/composables/useSiteI18n'
import SiteClientGuideDialog from './SiteClientGuideDialog.vue'
import '~/assets/theme.css'

const mounted: { unmount: () => void }[] = []

const MOCK_MANIFEST = {
  schemaVersion: 1,
  product: 'Saier Studio',
  tag: 'studio-v0.1.0',
  version: '0.1.0',
  prerelease: false,
  publishedAt: '2026-12-07T14:39:27Z',
  homepage: 'https://www.yunle.fun/apps/saier',
  releaseUrl: 'https://github.com/YunYouJun/saier/releases/tag/studio-v0.1.0',
  checksumsUrl: 'https://github.com/YunYouJun/saier/releases/download/studio-v0.1.0/SHA256SUMS.txt',
  assets: {
    macosNativeArm64Dmg: {
      name: 'Saier-Native-macos-arm64.dmg',
      url: 'https://github.com/YunYouJun/saier/releases/download/studio-v0.1.0/Saier-Native-macos-arm64.dmg',
      size: 10085907,
      sha256: '88660d24cf7c9ef9b271f0175991bb1a931a0b472d858f9ed879e23dbdfa05f2',
    },
    macosNativeArm64Zip: {
      name: 'Saier-Native-macos-arm64.zip',
      url: 'https://github.com/YunYouJun/saier/releases/download/studio-v0.1.0/Saier-Native-macos-arm64.zip',
      size: 9887631,
      sha256: '312e8811ac8f3462d1f3ebf92ce459eeeed946d7d542e79cca86459c689dcd87',
    },
    windowsX64Zip: {
      name: 'Saier-Studio-windows-x86_64.zip',
      url: 'https://github.com/YunYouJun/saier/releases/download/studio-v0.1.0/Saier-Studio-windows-x86_64.zip',
      size: 9155929,
      sha256: '821f040e80be5aa86d53ac1d2d26cebb5a71c32de80d653537c92dc00ae30d9d',
    },
    linuxX64Cli: {
      name: 'saier-studio-cli-linux-x86_64.tar.gz',
      url: 'https://github.com/YunYouJun/saier/releases/download/studio-v0.1.0/saier-studio-cli-linux-x86_64.tar.gz',
      size: 4300932,
      sha256: '9c3ed8ab7827dcd28d0cfedb41a8479dc62fe34d408a3bf39c4670fd0650aa35',
    },
    windowsX64Cli: {
      name: 'saier-studio-cli-windows-x86_64.zip',
      url: 'https://github.com/YunYouJun/saier/releases/download/studio-v0.1.0/saier-studio-cli-windows-x86_64.zip',
      size: 4199653,
      sha256: '90d4028d1e056739f44ad7914b975f1ae78367497eacb7f4270fea1569c26f33',
    },
    blenderExtension: {
      name: 'saier-studio-blender-bridge.zip',
      url: 'https://github.com/YunYouJun/saier/releases/download/studio-v0.1.0/saier-studio-blender-bridge.zip',
      size: 10270,
      sha256: 'a805c9ace4e79dd5b77de22be3bbb0dba83ac734b82fbf5640f4f5c13b2d8706',
    },
  },
}

afterEach(() => {
  for (const item of mounted.splice(0))
    item.unmount()
})

function mountDialog(fetchImpl: typeof fetch) {
  const close = vi.fn()
  const el = document.createElement('div')
  document.body.appendChild(el)
  const { text } = useSiteI18n()

  const app = createApp({
    setup() {
      return () => h(SiteClientGuideDialog, {
        downloadHref: 'https://www.yunle.fun/apps/saier',
        downloadPageHref: '/download',
        fetchImpl,
        labels: text.value.clientGuide,
        open: true,
        releasesHref: 'https://github.com/YunYouJun/saier/releases',
        onClose: close,
      })
    },
  })
  app.mount(el)

  const item = {
    close,
    el,
    unmount: () => {
      app.unmount()
      el.remove()
    },
  }
  mounted.push(item)
  return item
}

describe('site client guide dialog', () => {
  it('renders direct macOS, Windows, CLI, and Blender download links from the manifest', async () => {
    const fetchMock = vi.fn<typeof fetch>(async () =>
      new Response(JSON.stringify(MOCK_MANIFEST), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      }),
    )

    const { el } = mountDialog(fetchMock)

    await vi.waitFor(() => {
      expect(el.textContent).toContain('v0.1.0')
    })

    expect(fetchMock).toHaveBeenCalled()

    const macDmg = el.querySelector<HTMLAnchorElement>(`a[href="${MOCK_MANIFEST.assets.macosNativeArm64Dmg.url}"]`)
    const winZip = el.querySelector<HTMLAnchorElement>(`a[href="${MOCK_MANIFEST.assets.windowsX64Zip.url}"]`)
    const blender = el.querySelector<HTMLAnchorElement>(`a[href="${MOCK_MANIFEST.assets.blenderExtension.url}"]`)
    const downloadPage = el.querySelector<HTMLAnchorElement>('a[href="/download"]')
    const primaryCta = el.querySelector<HTMLAnchorElement>('.site-client-guide__primary')

    expect(macDmg).toBeTruthy()
    expect(winZip).toBeTruthy()
    expect(blender).toBeTruthy()
    expect(downloadPage).toBeTruthy()
    expect(primaryCta?.href).toContain('studio-v0.1.0/')
    expect(primaryCta?.target).toBe('_blank')
  })

  it('falls back cleanly to homepage and releases links when offline and closes on Escape', async () => {
    const fetchMock = vi.fn<typeof fetch>(async () =>
      new Response('offline', { status: 503 }),
    )

    const { close, el } = mountDialog(fetchMock)

    await vi.waitFor(() => {
      expect(fetchMock).toHaveBeenCalledTimes(3)
    })
    expect(fetchMock.mock.calls.map(call => call[0])).toEqual([
      'https://dl.yunle.fun/saier/studio-latest.json',
      'https://cdn.jsdelivr.net/gh/YunYouJun/saier@release-meta/studio-latest.json',
      'https://raw.githubusercontent.com/YunYouJun/saier/release-meta/studio-latest.json',
    ])
    await nextTick()

    const primaryCta = el.querySelector<HTMLAnchorElement>('.site-client-guide__primary')
    const releasesLink = el.querySelector<HTMLAnchorElement>('a[href="https://github.com/YunYouJun/saier/releases"]')
    const dialog = el.querySelector<HTMLElement>('[role="dialog"]')

    expect(primaryCta?.href).toBe('https://www.yunle.fun/apps/saier')
    expect(releasesLink).toBeTruthy()

    dialog?.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, key: 'Escape' }))
    expect(close).toHaveBeenCalledOnce()
  })
})
