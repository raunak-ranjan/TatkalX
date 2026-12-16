# TatkalX — Google Antigravity Build Brief

You are working inside the existing TatkalX repository. Continue from the current implementation; do not replace the app with a new scaffold or discard its UI.

## Product goal
Build a Windows-first Tauri 2 desktop companion that automates all permitted preparation around a Tatkal booking. A user saves a journey once and enables Automatic Mode. TatkalX should run a reliable local schedule, validate the saved journey, prepare the desktop/browser, open the official IRCTC website at the configured time, display/copy saved booking information, notify the user, and record the outcome.

## Non-negotiable boundaries
- Do not bypass CAPTCHA, OTP, login protections, rate limits, bot detection, device checks, or other IRCTC security controls.
- Do not spoof browser/device fingerprints, rotate identities/IPs, use undocumented/private IRCTC APIs, scrape protected pages, or automate protected checkout/booking submission.
- Do not store IRCTC passwords, OTPs, UPI PINs, card details, or Aadhaar numbers.
- Keep login, CAPTCHA/OTP, final booking submission, and payment approval user-controlled.
- Use only the official IRCTC website URL: https://www.irctc.co.in/nget/train-search
- Never claim a booking is guaranteed or that a seat is reserved before official confirmation.

## Existing stack
- Tauri 2 + Rust backend
- React 19 + TypeScript + Vite frontend
- Existing UI and journey editor are in `src/App.tsx` and `src/styles.css`.
- Current journey storage is `localStorage` in `src/storage.ts`; this is prototype-only and must be replaced before storing real passenger data in a release build.

## First milestone: Native automation foundation
Implement in this order:

1. Inspect the whole repository and run the existing frontend build. Fix existing TypeScript/runtime defects before adding features.
2. Create a Rust domain module for journeys and scheduled automation jobs. Use typed structs, validation, explicit error types, and unit tests.
3. Implement a scheduling calculation in `Asia/Kolkata`. Do not assume the journey date is always the originating-station departure date. Add fields for the train's originating-station departure date/time and the passenger's boarding station/date where applicable. Until train schedule data is available, mark the calculation as an estimate and require user confirmation.
4. Implement a native scheduler service that persists enabled jobs, prevents duplicate execution, handles missed schedules after restart, and uses monotonic waiting plus wall-clock revalidation. Never rely solely on a React `setInterval` for background scheduling.
5. Add a safe preparation action at the configured time: emit an event, send a desktop notification, bring TatkalX forward if possible, and open the official IRCTC booking page. Do not interact with the IRCTC page to submit forms or evade protections.
6. Add a per-journey Automatic Mode toggle, preparation lead-time setting, and a clear status: Disabled / Scheduled / Preparing / Action needed / Completed / Missed.
7. Add a visible activity log with timestamps and reasons for skipped/failed actions.
8. Add robust persistence. Prefer SQLite managed by Rust. Encrypt sensitive passenger fields using an OS-backed key store or a vetted Windows credential/DPAPI integration. Do not invent custom cryptography. If secure storage is not yet implemented, clearly label the data store as prototype-only and do not describe it as encrypted.
9. Add Windows startup support and a tray/background mode only after lifecycle behaviour is tested. Closing the main window should not silently terminate an enabled schedule; provide explicit Quit and Hide actions.
10. Add tests for timezone boundaries, class opening times, duplicate jobs, missed schedules, restart recovery, invalid journey data, and notification/open-url failure paths.

## UI requirements
- Preserve the current premium dark visual style.
- Add an Automation tab or section with a master status and per-journey schedule card.
- Show the exact scheduled local time in IST, the source date used, and whether the calculation is confirmed or estimated.
- Provide an obvious Pause All / Resume All control and an emergency Cancel action for each scheduled job.
- Never hide uncertainty. Show when Windows sleep, shutdown, no network, or app quit prevents a scheduled action.

## Engineering requirements
- Keep code modular: `scheduler`, `journey`, `storage`, `notifications`, `browser`, and `activity_log` modules.
- Use exact dependency versions where practical and commit a lockfile.
- Avoid `unwrap()`/`expect()` on user input or runtime paths.
- Do not swallow errors silently.
- Run `npm run build`, `cargo fmt --check`, `cargo clippy -- -D warnings`, and `cargo test` where the environment permits. Report any command that could not run and why.
- Do not mark a milestone complete unless tests/build actually pass.

## Definition of done for milestone 1
- Existing UI still builds and works.
- Rust can validate a journey and calculate a clearly labelled opening estimate in IST.
- A scheduled job can be saved, listed, cancelled, and safely triggered once.
- At trigger time the app can notify and open the official IRCTC page, without automating protected actions.
- Restart/missed-job behaviour is covered by tests.
- A readable README documents setup, permissions, limitations, and how to run the app.

Start by inspecting the codebase and presenting a short implementation plan. Then implement the first milestone in small, testable steps. Do not ask the user to repeat requirements already stated here.
