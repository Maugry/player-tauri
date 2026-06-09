# Tauri for the Umka Museum Kiosk: Feasibility Spike

**Date:** 2026-06-09
**Status:** Spike complete — running app + measured results. Companion to the
Electrobun research (`temp/electrobun-kiosk/research.md`) and the pre-build
feasibility note (`docs/research/2026-06-08-tauri-feasibility.md`).
**Verdict:** Viable. Tauri carries the real Umka Player with a thin Rust backend;
the renderer ports almost verbatim. Adopt-decision below.

This writeup is backed by an actual build (`prototype/player-tauri`), not a paper
study: the reference Electron renderer was ported onto Tauri v2 and run live against
the test contour.

## What was built

A full port of the Electron reference Player (`prototype/player`) onto **Tauri v2
(2.11.2)** with a **thin Rust backend**. The React + TypeScript + Vite + Tailwind 4 +
shadcn/ui renderer is reused almost unchanged; everything native lives in `src-tauri/`:

- **`window.electronAPI` bridge** (`src/runtime/tauri-bridge.ts`) — re-provides the exact
  10-method interface the renderer depends on, backed by Tauri `invoke()`/`listen()`. As a
  result `storage.ts`, `config.ts`, and `player.ts` were copied with **zero edits**.
- **Rust commands** (`commands.rs`) — settings load (next-to-exe → resource → app-data
  precedence), file ops, power control, and a streaming `download_media` (reqwest) with
  progress events and size validation.
- **`media-cache://` protocol** (`media.rs`) — an async custom URI scheme that honours the
  HTTP `Range` header and replies 200/206/416, so `<video>` seeks from the local cache.
- **MQTT transport** (`mqtt.rs`) — rumqttc owns the socket, LWT, and subscriptions; inbound
  traffic is emitted to the webview as `mqtt://message` / `mqtt://state` events. `mqtt.ts`
  keeps its public API and its pure `parseCommand`/`buildHeartbeat` helpers.

The only renderer changes were: swap `mqtt.ts`'s transport (mqtt.js → Rust commands), add
the bridge import to `main.tsx`, and drop one vestigial Electron-only line. The two
Electron-helper unit tests (`media-range`, `download-validate`) were re-implemented as Rust
tests. **97 frontend tests + 21 Rust tests pass.**

## Architecture

```
WebView (WebKitGTK / WebView2)                Rust core (src-tauri/)
  React renderer (ported verbatim)              commands.rs  — invoke handlers
   screens/ services/ hooks/ lib/               media.rs     — media-cache:// + Range
   runtime/tauri-bridge.ts  ── invoke() ──▶      mqtt.rs      — rumqttc transport + LWT
   services/mqtt.ts         ◀── emit() ───       cache.rs     — fs cache, mime, path guard
  IndexedDB (metadata) stays in the WebView.
```

System-webview model: no bundled Chromium. WebView2 on Windows (the kiosk target),
WebKitGTK 4.1 on Linux (dev). This is the source of both Tauri's tiny footprint and its
codec caveat (below).

## Capability assessment (observed in this build)

| Capability | Result | Notes |
|---|---|---|
| Video H.264/MP4 | **WORKS** | WebView2 plays H.264+AAC out of the box; WebKitGTK needs `gst-libav` (present on dev box). Browse + cached media rendered live. |
| Video H.265/HEVC | **GAP/CAVEAT** | Not guaranteed on either webview; on Windows needs the system HEVC Video Extensions per kiosk. → Standardize on H.264/MP4. |
| Audio (MP3/AAC) | **WORKS** | Same codec story as video; AAC/MP3 fine on both. |
| Seekable local video (byte ranges) | **WORKS** | `media-cache://` returns 206 + `Content-Range`; range resolution unit-tested (10 cases) and matches the Electron handler. |
| Fullscreen / frameless | **WORKS** | `fullscreen+decorations:false+alwaysOnTop+skipTaskbar` in prod config; dev override keeps `tauri dev` windowed. |
| True kiosk lockdown | **GAP** | No `kiosk:true`. Tauri cannot block Alt+Tab / Alt+F4 / Win key — needs Windows Assigned Access / Shell Launcher. Same OS-lockdown dependency Electron ultimately has. |
| Touch | **WORKS (expected)** | Passes through both webviews; selection/zoom/overscroll disabled via CSS. Full multi-touch QA belongs on Windows hardware. |
| Filesystem media cache | **WORKS** | Per-install-isolated cache dir (md5(exe-dir) hash), mirroring the Electron userData scheme. |
| MQTT client | **WORKS (verified live)** | rumqttc connected over WS to the staging broker with auth; published heartbeat every 10s (`kioskId:kiosk-tauri-test, version:0.1.0, uptime:0→10→20`). Native `mqtt://` TCP also supported (a real win over the renderer's WS-only constraint). |
| WebSocket / native TCP MQTT | **WORKS** | rumqttc `websocket` feature for ws/wss; native mqtt/mqtts for raw TCP. URL parser unit-tested. |
| Background content sync | **WORKS** | Renderer's existing sync + Rust `download_media` streaming with `download-progress` events. |
| LWT (Supervisor emulation) | **WORKS** | `set_last_will` posts the retained `offline` system/heartbeat on ungraceful drop. |
| Multi-window | **WORKS (not exercised)** | Tauri supports it; the kiosk is single-window. |
| Auto-update | **NOT BUILT** | `tauri-plugin-updater` (signed static manifest) available; out of scope for the spike. |
| IPC (main ↔ webview) | **WORKS** | `invoke` (commands) + `emit`/`listen` (events). Mockable in Vitest via `@tauri-apps/api/mocks`. |

## Measured comparison vs the Electron reference

| Metric | Tauri (this spike, Linux) | Electron reference (Windows) |
|---|---|---|
| App binary | **14 MB** (`app`, release ELF) | ~202 MB (`UMKA Player.exe` in win-unpacked) |
| Installer / package | **4.8 MB** (.deb / .rpm) | 107 MB portable .exe; 183 MB zip |
| Unpacked install | n/a (system webview) | **466 MB** (win-unpacked) |
| Idle RAM | main ~186 MB + WebProcess ~201 MB + net ~55 MB RSS; summed ~440 MB **RSS** (inflated by shared WebKitGTK mappings — PSS materially lower) | Electron typically ~150–300 MB across its processes |
| First build (cold deps) | ~67 s (debug); ~9 min full release incl. aws-lc C build | electron-builder packaging is minutes too |
| Incremental Rust rebuild | 2–4 s | n/a |
| Frontend bundle | 250 KB JS / 36 KB CSS (gzip 80 KB) | identical (same renderer) |

**Caveat (platform split):** Tauri numbers are Linux/WebKitGTK (dev); Electron numbers are
Windows (the kiosk target). Per project convention, Windows is authoritative for the kiosk.
The decisive, platform-independent signal is **install size: single-digit MB vs hundreds of
MB**, because Tauri ships no browser engine. RAM on Linux is webview-heavy (shared-lib RSS
overcounts); a fair RAM comparison must be run on Windows/WebView2, where the Edge runtime is
shared across the OS.

## Standard v1.26.5.1 conformance (Player MUST items, as built)

- **Local-first content** — media cached to disk, served via `media-cache://`; offline boot
  from cache supported by the unchanged renderer. ✅
- **MQTT status + heartbeat (10s)** — verified live on the broker. ✅
- **Command pipeline** (power/app/playback/volume/locale/loop) — `parseCommand` unchanged and
  its tests pass; subscriptions issued by the Rust transport. ✅
- **Two-tier liveness / Supervisor emulation** — `supervisor.ts` unchanged; system/heartbeat
  + LWT in place. ✅
- **Browse + Loop modes, idle reset, trigger pipeline** — renderer logic untouched; browse
  verified live. ✅ (Loop/trigger exercised by the ported test suite, full visual QA pending.)
- **Graceful offline** — `publishGracefulOffline` retained on clean shutdown. ✅

## Risks and blockers

**Medium**
- **Kiosk lockdown gap.** No `kiosk:true`; cannot block Alt+Tab / Alt+F4 / Win key. Needs
  Windows Assigned Access / Shell Launcher / Group Policy for true tamper-proofing. (Electron
  is only marginally better and also leans on OS lockdown in practice.)
- **H.265 dependency.** Neither webview guarantees HEVC. Mitigation: standardize the kiosk
  pipeline on H.264/MP4 — already the recommendation.
- **Rust learning curve.** The team (Misha, Vika) knows Electron/TS. The Rust surface here is
  small (~700 lines across 5 files) and well-bounded, but it is a new language to maintain.

**Low**
- **Linux↔Windows webview divergence** (DMABUF render flag, codec plugins) — dev-only noise;
  Windows is the QA source of truth.
- **In-memory range buffering** in the protocol handler — fine for the spike; switch to a
  streamed body if large-file memory pressure shows.
- **`wipe_database`** is a best-effort webview-dir wipe, less surgical than Electron's
  `session.clearStorageData`. Renderer-side `deleteDatabase` remains the primary recovery.
- **Power commands need privilege on Linux.** `system_shutdown`/`system_reboot` shell out to
  `shutdown`/`reboot`. On the Windows kiosk target `shutdown /s|/r` works directly; on Linux
  dev the `sudo` form needs a NOPASSWD sudoers entry (or switch to `systemctl poweroff` via
  logind/polkit) or the command silently no-ops. Wire this up before relying on remote
  power-off in a demo.
- **AppImage bundling** failed on this box (couldn't fetch `linuxdeploy` tooling); `.deb`/`.rpm`
  built fine. Irrelevant to the Windows kiosk target.

## Verdict and when to adopt

**Can we build a Standard-conformant Umka kiosk on Tauri? Yes — this spike is one.** The port
was low-churn precisely because the reference renderer already abstracts the native layer
behind one duck-typed object and one URL scheme; re-providing both was the whole job.

**What Tauri buys us:** ~20–100× smaller installs (system webview), native `mqtt://` TCP
(rumqttc) instead of WS-only, and a memory-safe backend. **What it costs:** a Rust surface to
maintain, the same OS-level lockdown dependency for true kiosk hardening, and the H.265 codec
caveat (shared with Electrobun and, on Windows, with Electron-on-WebView too).

**Recommendation:** Tauri is a credible path for the next-gen kiosk, stronger than Electrobun
on maturity and ecosystem. Before committing, run the two open Windows-only checks this Linux
spike could not settle: (1) WebView2 H.264 playback + 206-range seek on real kiosk hardware,
and (2) idle RAM/cold-start on Windows with the fixed WebView2 runtime
(`webviewInstallMode: fixedRuntime`, recommended so an Edge auto-update can't change codec
behavior under a deployed kiosk). If those pass, Tauri is adopt-ready for a pilot kiosk.

## How to run / verify

See `docs/manual-verification.md` for the full step-by-step (settings, VPN preflight, happy
paths, MQTT round-trip, edge cases). Quick start:

```bash
cd prototype/player-tauri && pnpm install
# put kiosk-settings.json next to the dev binary (src-tauri/target/debug/), then:
WEBKIT_DISABLE_DMABUF_RENDERER=1 pnpm tauri dev
```

## Sources

Build artifacts: `src-tauri/target/release/{app,bundle/deb,bundle/rpm}`. Live MQTT evidence:
heartbeats observed on `umka/kiosks/<kiosk-slug>/heartbeat` against the internal test contour.
Tauri docs: v2.tauri.app. rumqttc: docs.rs/rumqttc. Pre-build research:
`docs/research/2026-06-08-tauri-feasibility.md`. Design: `docs/superpowers/specs/2026-06-08-tauri-kiosk-spike-design.md`.
