import { describe, it, expect, beforeEach, afterEach } from 'vitest'
import { mockIPC, clearMocks } from '@tauri-apps/api/mocks'
import { installTauriBridge } from './tauri-bridge'

beforeEach(() => {
  // jsdom lacks WebCrypto that Tauri IPC ids rely on
  if (!('crypto' in window)) {
    Object.defineProperty(window, 'crypto', { value: { getRandomValues: (b: any) => b } })
  }
  delete (window as any).electronAPI
})
afterEach(() => clearMocks())

describe('tauri-bridge', () => {
  it('maps getMediaPath to the get_media_path command', async () => {
    mockIPC((cmd) => (cmd === 'get_media_path' ? '/tmp/cache' : undefined))
    installTauriBridge()
    expect(window.electronAPI).toBeDefined()
    await expect(window.electronAPI!.getMediaPath()).resolves.toBe('/tmp/cache')
  })

  it('maps fileExists and getFileSize', async () => {
    mockIPC((cmd, args: any) => {
      if (cmd === 'file_exists') return args.path === '/a'
      if (cmd === 'get_file_size') return args.path === '/a' ? 123 : -1
    })
    installTauriBridge()
    await expect(window.electronAPI!.fileExists('/a')).resolves.toBe(true)
    await expect(window.electronAPI!.getFileSize('/a')).resolves.toBe(123)
  })

  it('downloadMedia forwards force flag and returns the path', async () => {
    const seen: any = {}
    mockIPC((cmd, args: any) => {
      if (cmd === 'download_media') {
        Object.assign(seen, args)
        return '/tmp/cache/x.mp4'
      }
    })
    installTauriBridge()
    await expect(
      window.electronAPI!.downloadMedia('http://u/x', 'x', 'video/mp4', undefined, true),
    ).resolves.toBe('/tmp/cache/x.mp4')
    expect(seen.url).toBe('http://u/x')
    expect(seen.id).toBe('x')
    expect(seen.mimeType).toBe('video/mp4')
    expect(seen.force).toBe(true)
  })

  it('installs a no-op ipcRenderer stub', () => {
    installTauriBridge()
    expect(typeof (window as any).ipcRenderer.on).toBe('function')
    expect(() => (window as any).ipcRenderer.on('x', () => {})).not.toThrow()
  })
})
