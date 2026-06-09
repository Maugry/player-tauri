# Tauri Player — Manual Verification Guide

This guide walks through verifying the Tauri Umka Player spike (`prototype/player-tauri`)
against the live test contour. It covers happy paths, edge cases, and round-trips.
Commands are copy-paste ready. Linux is the dev platform; Windows is the kiosk target
(see *Codec caveat* — media QA is authoritative on Windows).

## Prerequisites

- Rust toolchain (`rustup`, stable). MSRV 1.77.2.
- Node 20+ and pnpm 10.
- Linux WebKitGTK deps: `webkit2gtk-4.1`, `libsoup-3.0`, `gst-libav` (for H.264).
- VPN to the test contour (`cms.example.local`). **Always confirm the VPN is up first** —
  the contour is unreachable without it.

```bash
cd prototype/player-tauri
pnpm install
```

## Configure settings

The app reads `kiosk-settings.json` from (in order): next-to-exe, the resource dir,
then the OS app-data dir. For `pnpm tauri dev` the dev binary lives at
`src-tauri/target/debug/`, so place the file there:

```bash
cat > src-tauri/target/debug/kiosk-settings.json <<'JSON'
{
  "kioskId": "kiosk-tauri-test",
  "kioskSlug": "kiosk-1-1",
  "serverUrl": "http://cms.example.local:40000",
  "mqttUrl": "ws://cms.example.local:49001",
  "mqttUsername": "kiosk",
  "mqttPassword": "<broker-password>",
  "museumId": "museum",
  "mode": "browse",
  "display": { "fullscreen": false, "cursor": true },
  "debug": { "showDevTools": true, "logLevel": "info" }
}
JSON
```

This file is git-ignored (it carries the broker credential). Use your contour's browse
kiosk slug here (`kiosk-1-1` is a placeholder); a loop-mode kiosk uses `"mode": "loop"`.
Real host, slugs, and credentials live in the private `kiosk-settings.json`, not in this repo.

## Connectivity preflight (VPN check)

```bash
curl -sS -m6 "http://cms.example.local:40000/api/kiosks?limit=1" -o /dev/null -w "CMS HTTP %{http_code}\n"
```

Expected: `CMS HTTP 200`. If it hangs or refuses, the VPN is down — fix that before continuing.

## Run

```bash
WEBKIT_DISABLE_DMABUF_RENDERER=1 pnpm tauri dev
```

`WEBKIT_DISABLE_DMABUF_RENDERER=1` works around a WebKitGTK DMABUF render regression on
Linux dev boxes; it is not needed on the Windows kiosk target.

## Happy paths

| # | Step | Expected |
|---|------|----------|
| 1 | App launches | A window opens (windowed in dev; fullscreen/frameless in a release build). The LoadingScreen shows, then content. |
| 2 | Settings load | DevTools console shows storage init using the Rust `get_media_path`; no `localhost:3001` fallback errors (those mean settings weren't found). |
| 3 | Content sync | The CMS is queried for `kiosk-1-1`; media downloads into the cache (watch the console / `download-progress`). |
| 4 | Browse renders | The browse menu shows the package's items. |
| 5 | Open a video | A menu item with video plays from the local cache via `media-cache://local/<file>`. |
| 6 | Seek the video | Drag the scrubber. Playback jumps — in DevTools → Network, the `media-cache://` request returns **206 Partial Content** with a `Content-Range` header. |
| 7 | Idle reset | Leave it untouched past the idle timeout; it returns to the screensaver/home. |

## MQTT round-trip (guide control)

Observe the kiosk's own publishes from a second terminal (native broker listener on 41883):

```bash
mosquitto_sub -h cms.example.local -p 41883 -u kiosk -P '<broker-password>' \
  -t 'umka/kiosks/kiosk-1-1/#' -v
```

Expected: a `.../heartbeat` line every ~10s carrying `{"kioskId":"kiosk-tauri-test","version":"0.1.0","uptime":N}`,
with `uptime` increasing by 10 each tick. A retained `.../status` is also present.

Now send a command to the kiosk and confirm it reacts:

```bash
# volume to 30
mosquitto_pub -h cms.example.local -p 41883 -u kiosk -P '<broker-password>' \
  -t 'umka/kiosks/kiosk-1-1/commands/volume' -m '30'

# play a specific media item
mosquitto_pub -h cms.example.local -p 41883 -u kiosk -P '<broker-password>' \
  -t 'umka/kiosks/kiosk-1-1/commands/playback' -m '{"action":"play","mediaId":"<id>"}'
```

Expected: the kiosk applies the volume / starts playback. The CMS kiosk view shows the
kiosk online (heartbeat + status).

## Edge cases

**Offline boot from cache.** Sync once so media is cached, then stop the CMS reachability
(drop VPN) and relaunch. Expected: the app still boots and plays cached content; sync
fails gracefully (logged), playback is unaffected.

**MQTT drop / reconnect.** While running, block the broker (drop VPN) for ~30s, then
restore. Expected: `isConnected` flips false on the `mqtt://state` event, then rumqttc
reconnects and heartbeats resume. On the ungraceful drop the broker fires the LWT —
`mosquitto_sub` on `.../system/heartbeat` shows the retained `offline` payload.

**Corrupted-DB recovery.** The renderer's IndexedDB `deleteDatabase` retry is the primary
path. The Rust `wipe_database` fallback clears only the known webview storage subtrees
(best-effort — see *Known gaps*).

**Stale-media re-download.** Change a media file's checksum/size on the CMS, re-sync.
Expected: `isCachedCopyStale` detects the mismatch and `download_media` is called with
`force=true`, replacing the cached file.

## Codec caveat (Linux dev vs Windows kiosk)

- **H.264/MP4 + AAC**: plays on both WebKitGTK (Linux, with `gst-libav`) and WebView2 (Windows).
- **H.265/HEVC**: not guaranteed on either; on Windows it needs the system HEVC Video
  Extensions per kiosk. **Standardize the kiosk media pipeline on H.264/MP4.**
- Linux↔Windows webview differences are expected, not bugs. **Windows hardware is the
  source of truth for media QA.**

## Known gaps (documented, not blockers)

- **Kiosk lockdown**: Tauri has no `kiosk: true`. The window is fullscreen + frameless +
  always-on-top + skip-taskbar, but Tauri cannot block Alt+Tab / Alt+F4 / the Windows key.
  True lockdown needs OS-level Assigned Access / Shell Launcher / Group Policy.
- **`wipe_database`** is a best-effort directory wipe, less surgical than Electron's
  `session.clearStorageData`.
- **Range responses** are buffered in memory in the Rust protocol handler (fine for the
  spike; revisit for very large files).
