# TatkalX

TatkalX is a Windows-first Tauri 2 desktop companion that automates permitted preparation around a Tatkal booking while keeping login, CAPTCHA/OTP, final submission, and payment strictly user-controlled.

## Features (Milestone 1)
- **Validated journey presets**: Train number, route, journey date, originating-station departure date/time, boarding station/date, travel class, lead time, and passenger profiles.
- **IST scheduling (`Asia/Kolkata`)**: Calculates Tatkal opening times (10:00 AM IST for AC classes, 11:00 AM IST for non-AC classes, 1 day prior to the originating departure date) and marks calculations as **Confirmed** or **Estimated**.
- **Native Rust background scheduler**: Persists enabled jobs in SQLite, uses bounded monotonic waits with wall-clock revalidation, prevents duplicate execution via idempotency keys, and recovers missed/interrupted jobs on restart.
- **Safe preparation action**: At trigger time, emits an in-app event, sends a Windows desktop notification, brings TatkalX forward, and opens only the official IRCTC train-search page (`https://www.irctc.co.in/nget/train-search`).
- **OS-backed local persistence**: Stores journeys and jobs in local SQLite (`tatkalx.sqlite3` in the Tauri app data directory) and protects passenger payloads using Windows DPAPI (`CryptProtectData` / `CryptUnprotectData`).
- **Tray & window lifecycle**: Closing the main window hides it to the system tray while schedules are active; explicit **Hide** and **Quit** controls are provided, along with an optional Windows startup toggle.
- **Activity log**: Records every armed schedule, trigger, pause/resume, cancellation, skip, and error with IST timestamps.

## Non-negotiable boundaries
TatkalX does **not** automate IRCTC login, CAPTCHA, OTP, ticket submission, checkout, or payment. It does not bypass anti-bot controls, spoof fingerprints, or call undocumented IRCTC endpoints. Do not store IRCTC passwords, OTPs, UPI PINs, card details, or Aadhaar numbers.

## Requirements
- Node.js 20+
- Rust stable (`cargo`, `rustfmt`, `clippy`)
- Windows build prerequisites for Tauri 2 (Microsoft C++ Build Tools and WebView2)

## Permissions & Capabilities
- `notification:default`: Windows desktop notifications when preparation triggers.
- `opener:default`: Opens `https://www.irctc.co.in/nget/train-search` in the default browser.
- `autostart:default`: Optional launch-on-Windows-login toggle.

## Known Limitations
- **System sleep / shutdown / offline**: Windows sleep, hibernation, shutdown, network outages, or quitting TatkalX via **Quit** or the tray menu will prevent a scheduled trigger. Missed windows are marked `Missed` on restart and never auto-launch late.
- **Schedule estimation**: Until live train schedule data is integrated, TatkalX relies on your confirmed originating-station departure date (or estimates from the journey date when omitted).

## Run & Verify
```bash
# Install frontend dependencies
npm install

# Run frontend typecheck + production build
npm run build

# Run Tauri desktop app in development
npm run tauri dev

# Build Windows installer / release binary
npm run tauri build

# Run Rust tests, formatter check, and linter
cargo test --manifest-path src-tauri/Cargo.toml
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings
```
