# TatkalX Automation Architecture

## Operating model
TatkalX is a local desktop preparation assistant. The user configures a journey and an opening-time schedule. A native Rust service owns scheduling so it is not dependent on a React component being mounted. At the configured time it validates the job, records an execution event, notifies the user, foregrounds the app when possible, and opens the official IRCTC website. The user performs authentication, verification, booking submission, and payment.

## Proposed modules
- `journey`: validated journey and passenger domain models.
- `schedule`: IST calculation, schedule state machine, duplicate prevention, missed-run recovery.
- `storage`: SQLite persistence and schema migrations.
- `secure_store`: OS-backed protection for sensitive local fields; no custom cryptography.
- `notifications`: Windows desktop notifications and in-app activity events.
- `browser`: opening the official IRCTC URL and basic browser readiness only.
- `activity_log`: durable audit trail of scheduled and executed actions.

## Schedule state machine
`Disabled -> Scheduled -> Preparing -> ActionNeeded -> Completed`

Exceptional states: `Missed`, `Failed`, `Cancelled`. A job must have an idempotency key so restarts or repeated timer ticks cannot trigger it twice. Missed jobs must never silently launch a late booking workflow; require a clear user choice to run preparation late or dismiss it.

## Reliability model
- Store schedules persistently before acknowledging that they are enabled.
- Re-check wall-clock time when a wait completes; do not trust a long sleep alone.
- Recover jobs on startup and explain missed schedules.
- Warn that Windows sleep/shutdown and network outages can prevent timely actions.
- Provide Pause All and per-job Cancel controls.

## Security model
- Never collect/store passwords, OTPs, UPI PINs, payment credentials, or Aadhaar numbers.
- Use Windows DPAPI or a vetted OS credential store for sensitive passenger data encryption keys.
- Keep database access local and use parameterized queries.
- Do not send passenger data to analytics or external services.

## Compliance boundary
No CAPTCHA/OTP bypass, bot-detection evasion, fingerprint spoofing, hidden API usage, automated booking submission, or payment approval. All IRCTC protected steps remain user-operated.

## Railway Data Provider & Caching (Milestone 2F / 3A)
- **Trait, Config & Capabilities (`src-tauri/src/train_provider.rs`)**: `TrainDataProvider` separates `search_trains`, `lookup_train`, and `lookup_running_status` behind `ProviderCapabilities` and `ProviderHealth`. `ProviderConfig` reads `TATKALX_RAILWAY_API_URL` / `TATKALX_RAILWAY_API_KEY` from backend env vars and redacts keys in `Debug` and `redact_api_key_in_text`.
- **Resilience (`SlidingWindowRateLimiter`, `execute_with_retry`)**: Enforces configurable sliding-window rate limits and retries transient errors (`Timeout`, `RateLimited`, `ProviderUnavailable`) with exponential backoff while never retrying `AuthenticationFailed` or `InvalidTrainNumber`.
- **Freshness & Cache TTL**: `FreshnessStatus` distinguishes `live`, `cached`, `stale`, `offlineReference`, `unverified`, and `unavailable`. `lookup_train` serves non-stale cached routes unless `force_refresh = Some(true)` is requested, and never promotes cached or offline data to `live`.

## Desktop Booking Copilot & Existing Chrome Integration (Milestone 3B)
- **Existing Chrome Integration (`src-tauri/src/browser.rs`)**: `detect_chrome_status` checks standard Windows Chrome paths and `tasklist` process presence; `launch_irctc_in_existing_chrome` opens `https://www.irctc.co.in/nget/train-search` in the user's existing default Chrome profile (never enabling `--remote-debugging-port`, never reading Chrome `Login Data` SQLite databases, and never switching profiles). Existing-tab DOM inspection/reuse is explicitly reported as unavailable without a user-installed Chrome extension.
- **Chrome Password Manager & Login States (`src-tauri/src/copilot.rs`)**: TatkalX never stores or collects IRCTC passwords; Chrome's native Password Manager handles saved credentials inside Chrome. 12 explicit `CopilotLoginState` values model browser launch, credential prompt, CAPTCHA/OTP waits, authenticated confirmation, session expiry, and connection errors.
- **Bounded Network Recovery**: `plan_network_retry` applies exponential backoff (`2.5s` initial, `30s` max, `0..=500ms` jitter, max `4` consecutive retries) with immediate cancellation, and blocks automatic retries on `UncertainSubmissionResponse`, `AuthenticationRequired`, and `CaptchaOrOtpRequired`.
- **PNR Storage (`PRAGMA user_version = 6`)**: `detect_visible_pnr_from_confirmation_text` requires explicit booking confirmation evidence alongside a 10-digit PNR; `pnr_records` stores user-confirmed PNRs without passenger PII, and live PNR status tracking is marked unavailable without an authorized CRIS/IRCTC API.

## Chrome Companion Extension & Native Messaging Bridge (Milestone 3C)
- **Manifest V3 Extension (`chrome-extension/`)**: Uses minimal permissions (`storage`, `activeTab`, `nativeMessaging`) and host permission `https://www.irctc.co.in/*` only. `page-state.ts` detects 11 conservative visible states (`UnknownPage` fallback; no cookie/token inspection). `journey-assistant.ts` and `passenger-assistant.ts` fill and verify permitted visible fields (max 4 Tatkal passengers) without reading passwords or submitting protected forms.
- **Windows Native Messaging Host (`src-tauri/src/native_host.rs`)**: Invoked by Chrome via stdio length-prefixed JSON (`com.tatkalx.bridge`, registered in `HKCU\Software\Google\Chrome\NativeMessagingHosts\com.tatkalx.bridge` with a validated 32-char extension ID). Validates message size (`<= 1 MiB`), event types, and page states, stores PII-free bridge events and queued desktop preparation commands in SQLite (`bridge_state`, `bridge_command_queue`), and exposes no unauthenticated HTTP server or `--remote-debugging-port`.
- **Fallback Safety**: Provider errors, timeouts, or missing `TATKALX_RAILWAY_API_URL`/`TATKALX_RAILWAY_API_KEY` configuration fall back to cached or offline reference results without modifying or corrupting saved journeys or encrypted passenger payloads.
