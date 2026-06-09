/**
 * Tauri runtime bridge. Re-provides the exact `window.electronAPI` surface the
 * ported renderer depends on, backed by Tauri commands/events. Installing this
 * (via installTauriBridge) makes storage.ts, config.ts, and player.ts run
 * unchanged under Tauri.
 */
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

type ProgressCb = (percent: number) => void
const progressCallbacks = new Map<string, ProgressCb>()
let progressListenerInstalled = false

async function ensureProgressListener() {
  if (progressListenerInstalled) return
  progressListenerInstalled = true
  await listen<{ id: string; percent: number }>('download-progress', (e) => {
    progressCallbacks.get(e.payload.id)?.(e.payload.percent)
  })
}

export function installTauriBridge(): void {
  const electronAPI = {
    loadSettings: () => invoke('load_settings'),
    getAppVersion: () => invoke<string>('get_app_version'),
    getMediaPath: () => invoke<string>('get_media_path'),
    downloadMedia: async (
      url: string,
      id: string,
      mimeType: string,
      onProgress?: ProgressCb,
      force?: boolean,
    ): Promise<string> => {
      if (onProgress) {
        progressCallbacks.set(id, onProgress)
        await ensureProgressListener()
      }
      try {
        return await invoke<string>('download_media', { url, id, mimeType, force: !!force })
      } finally {
        progressCallbacks.delete(id)
      }
    },
    fileExists: (path: string) => invoke<boolean>('file_exists', { path }),
    getFileSize: (path: string) => invoke<number>('get_file_size', { path }),
    clearMediaCache: () => invoke<void>('clear_media_cache'),
    wipeDatabase: () => invoke<void>('wipe_database'),
    shutdown: () => invoke<void>('system_shutdown'),
    reboot: () => invoke<void>('system_reboot'),
    quitApp: () => invoke<void>('quit_app'),
  }
  ;(window as any).electronAPI = electronAPI
  if (!(window as any).ipcRenderer) {
    ;(window as any).ipcRenderer = {
      on: () => {},
      off: () => {},
      send: () => {},
      invoke: async () => undefined,
    }
  }
}
