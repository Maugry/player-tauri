/**
 * MQTT Service
 * Handles communication with the MQTT broker for commands and status updates.
 *
 * Topic structure (aligned with Kiosk-Architecture.md):
 * - Commands: umka/kiosks/{slug}/commands/{type}
 * - Status: umka/kiosks/{slug}/status
 * - Heartbeat: umka/kiosks/{slug}/heartbeat
 *
 * Transport: under Tauri the socket lives in Rust (rumqttc). This service keeps
 * its public API and the pure parseCommand/buildHeartbeat helpers; connect/
 * publish delegate to the `mqtt_connect`/`mqtt_publish` commands and inbound
 * traffic arrives via the `mqtt://message` / `mqtt://state` events.
 */

import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { APP_VERSION } from '@/version'
import type { KioskCommand, KioskStatus, KioskHeartbeat, KioskSettings } from '@/types'

type CommandHandler = (command: KioskCommand) => void

export function buildHeartbeat(kioskId: string, startTime: number): KioskHeartbeat {
  return {
    kioskId,
    timestamp: new Date().toISOString(),
    version: APP_VERSION,
    uptime: Math.floor((Date.now() - startTime) / 1000),
  }
}

/**
 * Pure parser: maps a command topic leaf + raw payload to a KioskCommand,
 * or null if the payload does not match the leaf's expected shape (STANDARD
 * §Command topics). Callers MUST ignore null.
 */
export function parseCommand(leaf: string, raw: string): KioskCommand | null {
  switch (leaf) {
    case 'volume': {
      const n = Number(raw.trim())
      if (!Number.isFinite(n)) return null
      return { action: 'volume', value: Math.max(0, Math.min(100, Math.round(n))) }
    }
    case 'locale': {
      let v = raw.trim()
      try { const j = JSON.parse(raw); if (typeof j === 'string') v = j } catch { /* unquoted */ }
      return v ? { action: 'locale', value: v } : null
    }
    case 'loop': {
      const t = raw.trim()
      if (t !== 'true' && t !== 'false') return null
      return { action: 'loop', value: t === 'true' }
    }
    case 'power': {
      const p = raw.trim().replace(/^"|"$/g, '')
      if (p === 'off' || p === 'shutdown') return { action: 'power_off' }
      if (p === 'reboot') return { action: 'reboot' }
      return null
    }
    case 'playback': {
      let parsed: unknown
      try { parsed = JSON.parse(raw) } catch { return null }
      if (!parsed || typeof parsed !== 'object') return null
      const d = parsed as Record<string, unknown>
      switch (d.action) {
        case 'play': return { action: 'play', value: d.mediaId }
        case 'content': return { action: 'content', value: d.contentId }
        case 'seek': return { action: 'seek', value: d.value }
        case 'pause': case 'stop': case 'next': case 'prev': case 'home': case 'screensaver':
          return { action: d.action }
        case 'trigger_play': {
          const mediaId = d.mediaId
          const mediaUrl = d.mediaUrl
          if (typeof mediaId !== 'string' || typeof mediaUrl !== 'string') return null
          return {
            action: 'trigger_play',
            trigger: {
              mediaId, mediaUrl,
              mediaMimeType: typeof d.mediaMimeType === 'string' ? d.mediaMimeType : '',
              mediaTitle: typeof d.mediaTitle === 'string' ? d.mediaTitle : undefined,
            },
          }
        }
        default: return null
      }
    }
    case 'app': {
      let parsed: unknown
      try { parsed = JSON.parse(raw) } catch { return null } // bare-string => Supervisor's, ignore
      if (!parsed || typeof parsed !== 'object') return null
      const d = parsed as Record<string, unknown>
      if (typeof d.action !== 'string') return null
      switch (d.action) {
        case 'sync': return { action: 'sync' }
        case 'quit': return { action: 'quit' }
        case 'restart': return { action: 'restart' }
        case 'mode': return { action: 'mode', value: d.value }
        default: return null
      }
    }
    default:
      return null
  }
}

class MqttService {
  private settings: KioskSettings | null = null
  private commandHandlers: Set<CommandHandler> = new Set()
  private heartbeatInterval: ReturnType<typeof setInterval> | null = null
  private startTime = Date.now()
  private connected = false
  private unlistenMsg: UnlistenFn | null = null
  private unlistenState: UnlistenFn | null = null

  private getBaseTopic(): string {
    return `umka/kiosks/${this.settings?.kioskSlug}`
  }

  /**
   * Connect to the broker via the Rust transport. Rust owns the socket, sets the
   * LWT, and subscribes; inbound traffic comes back over Tauri events.
   */
  async connect(settings: KioskSettings): Promise<void> {
    this.settings = settings
    const base = `umka/kiosks/${settings.kioskSlug}`

    this.unlistenState = await listen<{ connected: boolean }>('mqtt://state', (e) => {
      this.connected = e.payload.connected
    })
    this.unlistenMsg = await listen<{ topic: string; payload: string }>('mqtt://message', (e) => {
      this.handleMessage(e.payload.topic, e.payload.payload)
    })

    console.log(`[MQTT] Connecting to ${settings.mqttUrl} via Rust transport...`)
    await invoke('mqtt_connect', {
      cfg: {
        url: settings.mqttUrl,
        clientId: `kiosk-${settings.kioskSlug}-${Date.now()}`,
        username: settings.mqttUsername || null,
        password: settings.mqttPassword || null,
        subscribe: [
          `${base}/commands/power`, `${base}/commands/app`, `${base}/commands/playback`,
          `${base}/commands/volume`, `${base}/commands/locale`, `${base}/commands/loop`,
        ],
        // Supervisor-emulation LWT: on ungraceful disconnect the broker publishes
        // an `offline` status to the retained system/heartbeat topic (STANDARD
        // §Supervisor topics). A real Sentinel would own this.
        will: {
          topic: `${base}/system/heartbeat`,
          payload: JSON.stringify({
            kioskId: settings.kioskId, status: 'offline', connectedAt: new Date().toISOString(),
          }),
          qos: 1, retain: true,
        },
      },
    })
    this.connected = true
    this.startHeartbeat()
  }

  private async publish(topic: string, payload: string, qos: number, retain: boolean): Promise<void> {
    try {
      await invoke('mqtt_publish', { topic, payload, qos, retain })
    } catch {
      /* offline; rumqttc buffers/reconnects */
    }
  }

  private handleMessage(topic: string, raw: string): void {
    const parts = topic.split('/')
    // umka/kiosks/{slug}/commands/{leaf}
    if (parts.length < 5 || parts[3] !== 'commands') return
    const command = parseCommand(parts[4], raw)
    if (!command) {
      console.warn(`[MQTT] Ignored payload on ${parts[4]}:`, raw)
      return
    }
    this.commandHandlers.forEach((handler) => {
      try { handler(command) } catch (err) { console.error('[MQTT] Command handler error:', err) }
    })
  }

  onCommand(handler: CommandHandler): () => void {
    this.commandHandlers.add(handler)
    return () => this.commandHandlers.delete(handler)
  }

  publishStatus(status: Omit<KioskStatus, 'kioskId' | 'timestamp'>): boolean {
    if (!this.settings) return false
    const full: KioskStatus = {
      ...status,
      kioskId: this.settings.kioskId,
      timestamp: new Date().toISOString(),
    }
    void this.publish(`${this.getBaseTopic()}/status`, JSON.stringify(full), 0, true)
    return true
  }

  private startHeartbeat(): void {
    if (this.heartbeatInterval) clearInterval(this.heartbeatInterval)
    this.publishHeartbeat()
    this.heartbeatInterval = setInterval(() => this.publishHeartbeat(), 10000)
  }

  private publishHeartbeat(): void {
    if (!this.settings) return
    void this.publish(
      `${this.getBaseTopic()}/heartbeat`,
      JSON.stringify(buildHeartbeat(this.settings.kioskId, this.startTime)),
      0, false,
    )
  }

  /**
   * Publish a system heartbeat (Supervisor emulation) to the retained
   * system/heartbeat topic. Reflects current liveness while alive.
   */
  publishSystemHeartbeat(payload: object): void {
    void this.publish(`${this.getBaseTopic()}/system/heartbeat`, JSON.stringify(payload), 0, true)
  }

  /**
   * Publish a graceful-offline status (Supervisor emulation) to the retained
   * system/heartbeat topic on clean shutdown.
   */
  publishGracefulOffline(payload: object): void {
    void this.publish(`${this.getBaseTopic()}/system/heartbeat`, JSON.stringify(payload), 1, true)
  }

  disconnect(): void {
    if (this.heartbeatInterval) {
      clearInterval(this.heartbeatInterval)
      this.heartbeatInterval = null
    }
    this.unlistenMsg?.()
    this.unlistenState?.()
    this.unlistenMsg = null
    this.unlistenState = null
    this.commandHandlers.clear()
    this.connected = false
  }

  get isConnected(): boolean {
    return this.connected
  }
}

// Singleton instance
export const mqttService = new MqttService()
