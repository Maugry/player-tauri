# Umka Kiosk Player — Tauri spike

A [Tauri v2](https://tauri.app) port of the Umka museum-kiosk Player, built as a feasibility
spike. It reuses the React renderer from the Electron reference Player
([`Maugry/Player`](https://github.com/Maugry/Player)) behind a thin Rust backend, and conforms
to the Umka Kiosk Standard (v1.26.5.1).

**This is a spike, not the production kiosk.** It exists to answer "can Tauri carry the real
Player, and what does it cost vs Electron?" — see [`RESEARCH.md`](./RESEARCH.md) for the
measured answer and adopt verdict.

## How it works

The renderer is copied from the reference Player almost verbatim. Its only couplings to the
native layer are re-provided, so screens and services run unchanged:

- **`src/runtime/tauri-bridge.ts`** re-installs the exact `window.electronAPI` surface over
  Tauri `invoke()`/`listen()`. `storage.ts`, `config.ts`, and `player.ts` needed zero edits.
- **`src/services/mqtt.ts`** keeps its public API and the pure `parseCommand`/`buildHeartbeat`
  helpers; only the transport is swapped to Rust.

The Rust core (`src-tauri/src/`) is small and focused:

| File | Responsibility |
|---|---|
| `commands.rs` | settings load, file ops, power control, streaming `download_media` with progress |
| `media.rs` | `media-cache://` async protocol with HTTP `Range` support (200/206/416) |
| `mqtt.rs` | rumqttc transport (ws/wss/mqtt/mqtts) + Last-Will, bridged to webview events |
| `cache.rs` | per-install cache dir, mime/ext maps, path-traversal guard |

```
WebView (WebView2 / WebKitGTK)            Rust core (src-tauri/)
  React renderer (reused)                   commands.rs  invoke handlers
   runtime/tauri-bridge.ts  ── invoke() ──▶  media.rs     media-cache:// + Range
   services/mqtt.ts         ◀── emit() ───   mqtt.rs      rumqttc + LWT
  IndexedDB (metadata) stays in the WebView. cache.rs     fs cache + guards
```

## Tech stack

Tauri v2 · Rust (MSRV 1.77.2) · rumqttc · reqwest · tokio · React 18 · Vite 7 · Tailwind 4 ·
shadcn/ui · Vitest · pnpm.

## Getting started

Prerequisites: Rust (stable, via `rustup`), Node 20+, pnpm 10. On Linux also the WebKitGTK
deps (`webkit2gtk-4.1`, `libsoup-3.0`, and `gst-libav` for H.264). On Windows the WebView2
runtime (preinstalled on Win 10 ≥1803 / Win 11).

```bash
pnpm install

# run the desktop app in dev (windowed)
pnpm tauri:dev          # on Linux dev boxes, prefix: WEBKIT_DISABLE_DMABUF_RENDERER=1

# tests
pnpm test               # frontend (Vitest)
cd src-tauri && cargo test   # Rust

# production bundle
pnpm tauri:build        # → src-tauri/target/release/ (binary + .deb/.rpm on Linux)
```

### Configuration

The app reads `kiosk-settings.json` (next-to-exe → resource dir → app-data, in that order).
A template is in [`kiosk-settings.example.json`](./kiosk-settings.example.json). Point
`serverUrl`/`mqttUrl` at your CMS/broker and set the kiosk slug. This file carries the broker
credential and is git-ignored — keep real hosts, slugs, and passwords out of the repo.

## Documentation

- [`RESEARCH.md`](./RESEARCH.md) — capability assessment, measured comparison vs Electron,
  Standard conformance, risks, and the adopt verdict.
- [`docs/manual-verification.md`](./docs/manual-verification.md) — step-by-step verification:
  happy paths, MQTT round-trip, edge cases, and the H.264/H.265 codec caveat.

## Status & known gaps

Viable; verified live against a test contour (boot → CMS sync → browse → MQTT heartbeat).
Documented limitations (details in `RESEARCH.md`): no single `kiosk: true` lockdown — true
tamper-proofing needs OS-level lockdown (Windows Assigned Access); H.265/HEVC is not
guaranteed by either webview, so standardize media on H.264/MP4; Linux power commands need
privilege (NOPASSWD sudo / logind); `wipe_database` is best-effort; range responses are
buffered in memory. Auto-update is not built (a noted Tauri capability).
