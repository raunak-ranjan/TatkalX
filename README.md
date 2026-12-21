# TatkalX

TatkalX is a Windows-first Tauri 2 desktop companion that automates permitted preparation around an Indian Railways Tatkal booking while keeping IRCTC login, CAPTCHA/OTP, final ticket submission, and payment strictly user-controlled.

## Features
- **Guided Dashboard & Readiness**: Shows the next scheduled Tatkal journey, live IST countdown, Automatic Mode status, browser readiness, journey readiness blockers, last preparation result, and a context-aware recommended action.
- **Validated Journey & Passenger Presets**: 5-digit train number, route, journey date, originating-station departure date/time, optional boarding station/date, Tatkal class rules (`2A`, `3A`, `3E`, `CC` at `10:00 AM IST`; `SL`, `FC`, `2S` at `11:00 AM IST`; `1A` and `EC` excluded per official IRCTC Tatkal FAQ), and up to **4 passengers** per Tatkal PNR with berth preferences.
- **Station & Train Reference Lookup**: Offline curated Indian Railways station directory (60 major stations with search aliases such as Allahabad/Mughalsarai/Calcutta/Madras/Bombay, clearly marked `Reference Match` vs `Manual / Unverified`) and capability-separated train search/route lookup (`12301`, `12302`, `12951`, `12002` offline reference fixtures) with SQLite route caching and manual-entry fallback. **No live railway schedule, running-status, or Tatkal seat-availability provider is connected.**
- **Native Rust Scheduler (`Asia/Kolkata`)**: Persists schedules atomically in SQLite, uses bounded monotonic waits with wall-clock revalidation, prevents duplicate triggers via idempotency keys, and recovers interrupted/missed schedules on restart without auto-launching late.
- **Safe Browser & Notification Actions**: Checks Windows default HTTPS browser readiness, suppresses duplicate launches within a 5-second cooldown, sends desktop notifications, brings TatkalX forward, and opens only `https://www.irctc.co.in/nget/train-search`.
- **OS-Backed Local Persistence & Safe Backups**: Stores journeys, schedules, settings, user-confirmed PNR records, and filtered activity logs in `%APPDATA%\com.tatkalx.desktop\tatkalx.sqlite3`, encrypts passenger payloads with Windows DPAPI (`CryptProtectData` / `CryptUnprotectData`), and provides validated SQLite online backups/restores in `%APPDATA%\com.tatkalx.desktop\backups\` without exporting plaintext passenger PII.
- **Desktop Booking Copilot & Existing Chrome Integration**: Detects Google Chrome installation/running state, opens `https://www.irctc.co.in/nget/train-search` in the user's existing default Chrome profile (preserving cookies and Google Chrome Password Manager autofill without reading password files or enabling remote debugging), provides bounded exponential-backoff network recovery, permitted field copy-assistance, and user-confirmed PNR storage.
- **Chrome Companion Extension (`chrome-extension/`)**: Manifest V3 extension scoped strictly to `https://www.irctc.co.in/*` communicating over Windows Chrome Native Messaging (`com.tatkalx.bridge` via `HKCU\Software\Google\Chrome\NativeMessagingHosts\com.tatkalx.bridge`). Reports visible IRCTC page states, assists with permitted journey & up to 4 passenger form fields with visible verification, detects visible confirmation/PNR evidence, and never reads passwords, bypasses CAPTCHA/OTP, or automates checkout/payment. See [chrome-extension/README.md](chrome-extension/README.md).
- **Windows Tray & Lifecycle Settings**: Persisted settings for desktop notifications, close-to-tray when schedules are active, start minimized to tray, and launch on Windows login.

## Installation & Windows Requirements
- **OS**: Windows 10 (1809+) or Windows 11 (x64) with Microsoft Edge WebView2 Runtime.
- **Installers**: Download or build the unsigned NSIS (`TatkalX_0.1.0_x64-setup.exe`) or WiX MSI (`TatkalX_0.1.0_x64_en-US.msi`) installer. Unsigned beta installers may trigger a Windows SmartScreen prompt.
- **Uninstall & Data Preservation**: Uninstalling via Windows *Settings → Apps* removes binaries and shortcuts while keeping `%APPDATA%\com.tatkalx.desktop\` intact unless manually deleted.

## First-Time Setup & How to Use
1. **Create a journey**: Click **New journey**, search offline reference trains or enter a 5-digit train number, search **From** / **To** (and optional **Boarding**) stations, set dates, class (`2A`, `3A`, `CC`, `3E` at `10:00 AM IST`; `SL`, `FC`, `2S` at `11:00 AM IST`; `1A`/`EC` excluded), and up to 4 passengers with berth preferences.
2. **Confirm origin date & route**: Confirm the train's **originating-station departure date** and manually confirm the **route** against official IRCTC.
3. **Enable Automatic Mode**: Check **Enable Automatic Mode** and save. At trigger time, TatkalX notifies you, foregrounds the app, and opens `https://www.irctc.co.in/nget/train-search`.
4. **Complete booking manually**: Perform IRCTC login, CAPTCHA/OTP, passenger selection, and payment approval yourself, then click **Mark Prep Done** to close the reminder.
5. **Backup & Recovery**: Use **Automation → Database Backup & Recovery → Create Backup** to save a validated SQLite online backup in `%APPDATA%\com.tatkalx.desktop\backups\`. Restoring creates a pre-restore safety backup first. **DPAPI limitation**: Passenger data remains encrypted for your current Windows user account and cannot be decrypted under a different Windows user account or machine.

## Railway Data Provider & Freshness Architecture
- **Provider Assessment & Selection**:
  - **CRIS / IRCTC B2B PSP / Project Pravah** (`https://www.irctc.co.in`, `https://cris.org.in`): *Official & authorized*, but requires enterprise PSP onboarding, Rolling Deposit System (RDS) security fees, CERT-In compliance, and static IP allowlisting — not openly accessible.
  - **data.gov.in / DataMeet**: *Public static datasets* (CSV/JSON dumps only; no live API, schedules can be outdated).
  - **RailRadar / RailCore** (`https://railradar.in`, `https://railcore.tech`): *Commercially licensed third-party aggregator* (Free tier 500 req/month personal evaluation without PNR/seat availability; paid commercial tiers ₹699–₹6,499/month; non-official).
  - **IndianRailAPI** (`https://indianrailapi.com`) & **RapidAPI IRCTC wrappers**: *Non-official / non-commercial or unclear authorization* (student sandboxes or third-party scraping wrappers).
  - **Selected Baseline**: Because no free authorized official live API is accessible without commercial onboarding or user-supplied paid API credentials, TatkalX uses `ReferenceFixtureProvider` (`offlineReference`) behind a production `TrainDataProvider` abstraction with `ProviderConfig`, `SlidingWindowRateLimiter`, exponential backoff retry (`execute_with_retry`), API-key redaction, and `ProviderHealth`.
- **Capabilities**:
  - Station search (code, name, city, state, aliases) & Train search/route lookup: **Available (Offline Reference + SQLite Cache)**
  - Live running status & Tatkal seat availability: **Unavailable** (explicitly reported as `false` in `ProviderCapabilities`; users check official IRCTC directly).
- **Freshness States**: Every train search and route lookup carries an explicit state: `live`, `cached`, `stale` (older than `ttl_minutes`, default `1440` min / 24h), `offlineReference`, `unverified`, or `unavailable`. Offline mode preserves all saved journeys and cached routes.
- **Future Authorized Provider Credentials**: When an authorized endpoint is available, configure `TATKALX_RAILWAY_API_URL` and `TATKALX_RAILWAY_API_KEY` as backend environment variables. Credentials are redacted in `Debug` logs and errors, never hardcoded, and never exposed to the React frontend; passenger PII is never sent to data providers.
- **Mock-Provider Testing**: Deterministic Rust unit tests verify search, route ordering, timeouts, auth failures, rate limits, exponential backoff retries, API-key redaction, TTL expiration, and offline fallback using in-memory mock providers (`cargo test --manifest-path src-tauri/Cargo.toml`).

## Known Limitations
- **Computer must stay on & awake**: Local scheduling runs only while TatkalX is running (including hidden in the system tray). Quitting TatkalX, Windows sleep/hibernation, shutdown, or network loss prevents scheduled triggers.
- **No live railway data, running status, or seat availability**: No authorized CRIS/NTES/IRCTC live provider is connected; offline fixtures are not authoritative, and TatkalX cannot verify live running status or Tatkal seat availability.
- **Booking & payment remain user-controlled**: IRCTC login, CAPTCHA, OTP, final ticket submission, and UPI/payment approval are never automated.
- **DPAPI account binding**: Encrypted passenger records and SQLite backups cannot be decrypted by a different Windows user account.
- **Unsigned installers**: Until a trusted Windows Authenticode certificate is configured, locally or CI-built installers are unsigned and may trigger Windows SmartScreen warnings.

## Requirements & Build From Source
- Node.js 20+
- Rust stable (`x86_64-pc-windows-msvc`, `rustfmt`, `clippy`)
- Windows build prerequisites for Tauri 2 (Microsoft C++ Build Tools, WebView2, and WiX Toolset / NSIS for installers)

```bash
# Install frontend dependencies
npm ci

# Build frontend
npm run build

# Run in Tauri desktop dev mode
npm run tauri dev

# Build unsigned Windows installers (NSIS .exe and MSI .msi)
npm run tauri build

# Run Rust formatting, linter, and test suite
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml
```

See [docs-release-and-signing.md](docs-release-and-signing.md) for the release checklist, upgrade/uninstall data safety, code-signing setup, and manual installation test guide.
