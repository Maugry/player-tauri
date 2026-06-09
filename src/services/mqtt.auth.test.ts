import { describe, it, expect, beforeEach, afterEach } from 'vitest'
import { mockIPC, clearMocks } from '@tauri-apps/api/mocks'
import { mqttService } from '@/services/mqtt'

const base = {
  kioskId: 'k1', kioskSlug: 'kiosk-1', serverUrl: 'http://x', mqttUrl: 'ws://x:9001',
  museumId: 'm', mode: 'browse' as const,
}

beforeEach(() => {
  if (!('crypto' in window)) {
    Object.defineProperty(window, 'crypto', { value: { getRandomValues: (b: any) => b } })
  }
})
afterEach(() => { mqttService.disconnect(); clearMocks() })

describe('mqtt auth', () => {
  it('passes username/password and the LWT + subscriptions to mqtt_connect', async () => {
    let cfg: any
    mockIPC((cmd, args: any) => {
      if (cmd === 'mqtt_connect') cfg = args.cfg
    })
    await mqttService.connect({ ...base, mqttUsername: 'user', mqttPassword: 'pass' })
    expect(cfg.username).toBe('user')
    expect(cfg.password).toBe('pass')
    // LWT targets the retained system/heartbeat topic with an offline payload
    expect(cfg.will.topic).toBe('umka/kiosks/kiosk-1/system/heartbeat')
    expect(JSON.parse(cfg.will.payload).status).toBe('offline')
    expect(cfg.will.retain).toBe(true)
    // Subscribes to all six command leaves
    expect(cfg.subscribe).toContain('umka/kiosks/kiosk-1/commands/power')
    expect(cfg.subscribe).toHaveLength(6)
  })

  it('passes null credentials when absent', async () => {
    let cfg: any
    mockIPC((cmd, args: any) => {
      if (cmd === 'mqtt_connect') cfg = args.cfg
    })
    await mqttService.connect({ ...base })
    expect(cfg.username).toBeNull()
    expect(cfg.password).toBeNull()
  })
})
