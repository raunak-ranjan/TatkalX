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

## Railway Data Provider & Caching (Milestone 2F)
- **Trait & Capabilities (`src-tauri/src/train_provider.rs`)**: `TrainDataProvider` separates `search_trains`, `lookup_train`, and `running_status` behind `ProviderCapabilities` (`supports_station_search`, `supports_train_search`, `supports_train_routes`, `supports_running_status`, `supports_seat_availability`).
- **Freshness & Cache TTL**: `FreshnessStatus` distinguishes `live`, `cached`, `stale`, `offlineReference`, `unverified`, and `unavailable`. `train_routes_cache` (`PRAGMA user_version = 4`) stores `provider_id` and `ttl_minutes`, re-evaluating freshness against `Asia/Kolkata` wall time on read and never promoting cached or offline data to `live`.
- **Fallback Safety**: Provider errors, timeouts, or missing `TATKALX_RAILWAY_API_URL`/`TATKALX_RAILWAY_API_KEY` configuration fall back to cached or offline reference results without modifying or corrupting saved journeys or encrypted passenger payloads.
