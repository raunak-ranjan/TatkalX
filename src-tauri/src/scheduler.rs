use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, TimeZone};
use chrono_tz::Asia::Kolkata;
use chrono_tz::Tz;
use tokio::sync::Notify;
use uuid::Uuid;

use crate::activity_log::{ActivityEntry, ActivityLevel};
use crate::browser::UrlOpener;
use crate::journey::Journey;
use crate::notifications::{AutomationEventPayload, Notifier};
use crate::schedule::{build_schedule_job, ist_now, ScheduleJob, ScheduleStatus};
use crate::storage::{Storage, StorageError};

const SETTING_PAUSED: &str = "scheduler_paused";
pub const SETTING_NOTIFICATIONS_ENABLED: &str = "notifications_enabled";
pub const SETTING_CLOSE_TO_TRAY: &str = "close_to_tray";
pub const SETTING_START_MINIMIZED: &str = "start_minimized";
const MAX_MONOTONIC_WAIT: Duration = Duration::from_secs(15);
const CLOCK_SKEW_THRESHOLD_MS: i64 = 60_000;

struct ActivityEvent<'a> {
    now_ist: DateTime<Tz>,
    journey_id: Option<String>,
    job_id: Option<String>,
    level: ActivityLevel,
    action: &'a str,
    state_transition: Option<&'a str>,
    success: bool,
    message: &'a str,
}

pub trait Clock: Send + Sync {
    fn now_ist(&self) -> DateTime<Tz>;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ist(&self) -> DateTime<Tz> {
        ist_now()
    }
}

#[derive(Clone)]
pub struct SchedulerService {
    storage: Storage,
    notifier: Arc<dyn Notifier>,
    opener: Arc<dyn UrlOpener>,
    clock: Arc<dyn Clock>,
    wake: Arc<Notify>,
    last_tick: Arc<Mutex<Option<(i64, Instant)>>>,
}

impl SchedulerService {
    pub fn new(storage: Storage, notifier: Arc<dyn Notifier>, opener: Arc<dyn UrlOpener>) -> Self {
        Self::with_clock(storage, notifier, opener, Arc::new(SystemClock))
    }

    pub fn with_clock(
        storage: Storage,
        notifier: Arc<dyn Notifier>,
        opener: Arc<dyn UrlOpener>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            storage,
            notifier,
            opener,
            clock,
            wake: Arc::new(Notify::new()),
            last_tick: Arc::new(Mutex::new(None)),
        }
    }

    pub fn spawn_background_loop(&self) {
        let svc = self.clone();
        tauri::async_runtime::spawn(async move {
            svc.recover_on_startup_at(svc.clock.now_ist());
            loop {
                let now = svc.clock.now_ist();
                svc.tick_at(now);

                let wait_duration = svc.next_wait_duration(now);
                tokio::select! {
                    _ = tokio::time::sleep(wait_duration) => {}
                    _ = svc.wake.notified() => {}
                }
            }
        });
    }

    pub fn notify_change(&self) {
        self.wake.notify_one();
    }

    pub fn is_paused(&self) -> Result<bool, StorageError> {
        Ok(self.storage.get_setting(SETTING_PAUSED)?.as_deref() == Some("true"))
    }

    pub fn set_paused(&self, paused: bool) -> Result<(), StorageError> {
        self.storage
            .set_setting(SETTING_PAUSED, if paused { "true" } else { "false" })?;
        self.log_activity(
            ist_now(),
            None,
            None,
            if paused {
                ActivityLevel::Warning
            } else {
                ActivityLevel::Info
            },
            if paused { "pause_all" } else { "resume_all" },
            if paused {
                "All scheduled automations paused by user."
            } else {
                "Scheduled automations resumed by user."
            },
        );
        self.notifier.emit_update(AutomationEventPayload {
            kind: if paused { "paused" } else { "resumed" }.to_string(),
            job_id: None,
            message: if paused {
                "Automation paused".to_string()
            } else {
                "Automation resumed".to_string()
            },
        });
        self.notify_change();
        Ok(())
    }

    pub fn save_journey_and_schedule(&self, journey: &Journey) -> Result<ScheduleJob, String> {
        let now = ist_now();
        let job = build_schedule_job(journey, now).map_err(|e| e.to_string())?;
        self.storage
            .upsert_journey_and_schedule_tx(journey, &job)
            .map_err(|e| e.to_string())?;
        self.record_schedule_sync_activity(now, journey, &job);
        Ok(job)
    }

    pub fn sync_journey_schedule(&self, journey: &Journey) -> Result<ScheduleJob, String> {
        let now = ist_now();
        let job = build_schedule_job(journey, now).map_err(|e| e.to_string())?;
        self.storage
            .upsert_schedule_job(&job)
            .map_err(|e| e.to_string())?;
        self.record_schedule_sync_activity(now, journey, &job);
        Ok(job)
    }

    fn record_schedule_sync_activity(
        &self,
        now: DateTime<Tz>,
        journey: &Journey,
        job: &ScheduleJob,
    ) {
        let (level, action, msg) = match job.status {
            ScheduleStatus::Disabled => (
                ActivityLevel::Info,
                "schedule_disabled",
                format!(
                    "Automatic mode disabled for {} ({}).",
                    journey.train_number, journey.train_name
                ),
            ),
            ScheduleStatus::Missed => (
                ActivityLevel::Warning,
                "schedule_missed",
                format!(
                    "Opening window {} already passed for {} ({}). Marked as Missed.",
                    job.opening_time_ist, journey.train_number, journey.train_name
                ),
            ),
            ScheduleStatus::Scheduled => (
                ActivityLevel::Info,
                "schedule_armed",
                format!(
                    "Scheduled {} ({}) for {} IST (opening {} IST, {}).",
                    journey.train_number,
                    journey.train_name,
                    job.trigger_time_ist,
                    job.opening_time_ist,
                    match job.precision {
                        crate::schedule::CalculationPrecision::Confirmed => "Confirmed",
                        crate::schedule::CalculationPrecision::Estimated => "Estimated",
                    }
                ),
            ),
            _ => (
                ActivityLevel::Info,
                "schedule_updated",
                "Schedule updated.".to_string(),
            ),
        };

        let (transition, success) = match job.status {
            ScheduleStatus::Disabled => (Some("Scheduled -> Disabled"), true),
            ScheduleStatus::Missed => (Some("Scheduled -> Missed"), false),
            ScheduleStatus::Scheduled => (Some("Ready -> Scheduled"), true),
            _ => (None, true),
        };

        self.log_transition(ActivityEvent {
            now_ist: now,
            journey_id: Some(journey.id.clone()),
            job_id: Some(job.id.clone()),
            level,
            action,
            state_transition: transition,
            success,
            message: &msg,
        });
        if job.status == ScheduleStatus::Scheduled {
            self.maybe_notify(
                &format!(
                    "TatkalX: Scheduled {} {}",
                    journey.train_number, journey.train_name
                ),
                &msg,
            );
        }
        self.notify_change();
    }

    pub fn recover_on_startup_at(&self, now_ist: DateTime<Tz>) {
        let now_ms = now_ist.timestamp_millis();
        let jobs = match self.storage.list_schedule_jobs() {
            Ok(j) => j,
            Err(e) => {
                let err_msg = format!("Failed to load schedules on startup: {e}");
                self.log_transition(ActivityEvent {
                    now_ist,
                    journey_id: None,
                    job_id: None,
                    level: ActivityLevel::Error,
                    action: "startup_recovery_error",
                    state_transition: None,
                    success: false,
                    message: &err_msg,
                });
                return;
            }
        };

        let mut recovered_missed = 0usize;
        let mut active_scheduled = 0usize;

        for job in jobs {
            if job.status == ScheduleStatus::Preparing {
                let reason =
                    "App restarted while preparation was in progress; verify IRCTC manually.";
                let _ = self.storage.update_job_status(
                    &job.id,
                    ScheduleStatus::Missed,
                    Some(reason.to_string()),
                    None,
                    now_ms,
                );
                self.log_transition(ActivityEvent {
                    now_ist,
                    journey_id: Some(job.journey_id),
                    job_id: Some(job.id),
                    level: ActivityLevel::Warning,
                    action: "startup_recovery_preparing",
                    state_transition: Some("Preparing -> Missed"),
                    success: false,
                    message: reason,
                });
                recovered_missed += 1;
            } else if job.status == ScheduleStatus::BrowserReady {
                let msg = "App restarted after IRCTC was opened; user action still required.";
                let _ = self.storage.update_job_status(
                    &job.id,
                    ScheduleStatus::ActionNeeded,
                    None,
                    None,
                    now_ms,
                );
                self.log_transition(ActivityEvent {
                    now_ist,
                    journey_id: Some(job.journey_id),
                    job_id: Some(job.id),
                    level: ActivityLevel::Info,
                    action: "startup_recovery_browser_ready",
                    state_transition: Some("BrowserReady -> ActionNeeded"),
                    success: true,
                    message: msg,
                });
            } else if job.status == ScheduleStatus::Scheduled && now_ms > job.opening_timestamp_ms {
                let reason = "Missed scheduled window while app was closed, sleeping, or offline.";
                let _ = self.storage.update_job_status(
                    &job.id,
                    ScheduleStatus::Missed,
                    Some(reason.to_string()),
                    None,
                    now_ms,
                );
                self.log_transition(ActivityEvent {
                    now_ist,
                    journey_id: Some(job.journey_id),
                    job_id: Some(job.id),
                    level: ActivityLevel::Warning,
                    action: "startup_recovery_missed",
                    state_transition: Some("Scheduled -> Missed"),
                    success: false,
                    message: reason,
                });
                recovered_missed += 1;
            } else if job.status == ScheduleStatus::Scheduled {
                active_scheduled += 1;
            }
        }

        if recovered_missed > 0 || active_scheduled > 0 {
            let summary = format!(
                "Startup recovery: {active_scheduled} active schedule(s) restored, {recovered_missed} missed."
            );
            self.log_transition(ActivityEvent {
                now_ist,
                journey_id: None,
                job_id: None,
                level: if recovered_missed > 0 {
                    ActivityLevel::Warning
                } else {
                    ActivityLevel::Info
                },
                action: "startup_recovery_completed",
                state_transition: None,
                success: true,
                message: &summary,
            });
            if recovered_missed > 0 {
                self.maybe_notify("TatkalX: Missed Schedule on Startup", &summary);
            }
        }
    }

    pub fn tick_at(&self, now_ist: DateTime<Tz>) {
        let now_ms = now_ist.timestamp_millis();
        self.check_clock_anomaly(now_ist, now_ms);
        let paused = self.is_paused().unwrap_or(false);

        let jobs = match self.storage.list_schedule_jobs() {
            Ok(j) => j,
            Err(e) => {
                self.log_activity(
                    now_ist,
                    None,
                    None,
                    ActivityLevel::Error,
                    "scheduler_tick_error",
                    &format!("Failed to read scheduled jobs: {e}"),
                );
                return;
            }
        };

        for job in jobs {
            if job.status != ScheduleStatus::Scheduled {
                continue;
            }

            if now_ms > job.opening_timestamp_ms {
                let reason = if paused {
                    "Opening window passed while automation was paused."
                } else {
                    "Missed scheduled window (system sleep, clock jump, or offline past opening time)."
                };
                let _ = self.storage.update_job_status(
                    &job.id,
                    ScheduleStatus::Missed,
                    Some(reason.to_string()),
                    None,
                    now_ms,
                );
                self.log_transition(ActivityEvent {
                    now_ist,
                    journey_id: Some(job.journey_id.clone()),
                    job_id: Some(job.id.clone()),
                    level: ActivityLevel::Warning,
                    action: "job_missed",
                    state_transition: Some("Scheduled -> Missed"),
                    success: false,
                    message: reason,
                });
                self.maybe_notify("TatkalX: Schedule Missed", reason);
                self.notifier.emit_update(AutomationEventPayload {
                    kind: "missed".to_string(),
                    job_id: Some(job.id),
                    message: reason.to_string(),
                });
                continue;
            }

            if paused {
                continue;
            }

            if now_ms >= job.trigger_timestamp_ms {
                self.execute_claimed_preparation(&job, now_ist, false);
            }
        }
    }

    fn check_clock_anomaly(&self, now_ist: DateTime<Tz>, now_ms: i64) {
        let mono_now = Instant::now();
        let Ok(mut guard) = self.last_tick.lock() else {
            return;
        };
        if let Some((prev_wall_ms, prev_mono)) = *guard {
            let wall_delta_ms = now_ms - prev_wall_ms;
            let mono_delta_ms =
                i64::try_from(mono_now.duration_since(prev_mono).as_millis()).unwrap_or(i64::MAX);
            if wall_delta_ms < -5_000 {
                self.log_activity(
                    now_ist,
                    None,
                    None,
                    ActivityLevel::Warning,
                    "clock_jump_backward",
                    &format!(
                        "System clock moved backward by {}s; revalidating schedules against IST.",
                        (-wall_delta_ms) / 1000
                    ),
                );
            } else if wall_delta_ms - mono_delta_ms > CLOCK_SKEW_THRESHOLD_MS {
                self.log_activity(
                    now_ist,
                    None,
                    None,
                    ActivityLevel::Warning,
                    "sleep_wake_or_clock_jump",
                    &format!(
                        "Detected system sleep/wake or forward clock jump ({}s); revalidating schedules.",
                        (wall_delta_ms - mono_delta_ms) / 1000
                    ),
                );
            }
        }
        *guard = Some((now_ms, mono_now));
    }

    fn execute_claimed_preparation(
        &self,
        job: &ScheduleJob,
        now_ist: DateTime<Tz>,
        is_late_manual: bool,
    ) {
        let now_ms = now_ist.timestamp_millis();
        if !is_late_manual {
            match self
                .storage
                .try_claim_job_for_preparation(&job.id, &job.idempotency_key, now_ms)
            {
                Ok(true) => {}
                Ok(false) => return, // Already claimed/triggered; prevent duplicate execution
                Err(e) => {
                    self.log_activity(
                        now_ist,
                        Some(job.journey_id.clone()),
                        Some(job.id.clone()),
                        ActivityLevel::Error,
                        "claim_failed",
                        &format!("Could not claim job: {e}"),
                    );
                    return;
                }
            }
        } else {
            match self.storage.try_claim_late_preparation(&job.id, now_ms) {
                Ok(true) => {}
                Ok(false) => return,
                Err(e) => {
                    self.log_activity(
                        now_ist,
                        Some(job.journey_id.clone()),
                        Some(job.id.clone()),
                        ActivityLevel::Error,
                        "late_claim_failed",
                        &format!("Could not claim late preparation: {e}"),
                    );
                    return;
                }
            }
        }

        let journey = match self.storage.get_journey(&job.journey_id) {
            Ok(Some(j)) => j,
            Ok(None) => {
                let reason = "Journey record not found at trigger time.";
                let _ = self.storage.update_job_status(
                    &job.id,
                    ScheduleStatus::Failed,
                    Some(reason.to_string()),
                    None,
                    now_ms,
                );
                self.log_activity(
                    now_ist,
                    Some(job.journey_id.clone()),
                    Some(job.id.clone()),
                    ActivityLevel::Error,
                    "preparation_failed",
                    reason,
                );
                return;
            }
            Err(e) => {
                let reason = format!("Database error loading journey: {e}");
                let _ = self.storage.update_job_status(
                    &job.id,
                    ScheduleStatus::Failed,
                    Some(reason.clone()),
                    None,
                    now_ms,
                );
                self.log_activity(
                    now_ist,
                    Some(job.journey_id.clone()),
                    Some(job.id.clone()),
                    ActivityLevel::Error,
                    "preparation_failed",
                    &reason,
                );
                return;
            }
        };

        let prep_msg = format!(
            "Preparation started for {} ({}) — {} -> {}.",
            journey.train_number, journey.train_name, journey.from, journey.to
        );
        self.log_transition(ActivityEvent {
            now_ist,
            journey_id: Some(journey.id.clone()),
            job_id: Some(job.id.clone()),
            level: ActivityLevel::Info,
            action: "preparation_started",
            state_transition: Some("Scheduled -> Preparing"),
            success: true,
            message: &prep_msg,
        });

        let title = format!(
            "TatkalX: {} {} ({})",
            journey.train_number,
            journey.train_name,
            journey.travel_class.code()
        );
        let body = format!(
            "{} -> {} | Opening {} IST. Complete login, CAPTCHA, and payment on IRCTC.",
            journey.from, journey.to, job.opening_time_ist
        );

        if self.notifications_enabled() {
            if let Err(e) = self.notifier.notify_preparation(&title, &body) {
                let err_msg = format!("Desktop notification failed: {e}");
                self.log_transition(ActivityEvent {
                    now_ist,
                    journey_id: Some(journey.id.clone()),
                    job_id: Some(job.id.clone()),
                    level: ActivityLevel::Warning,
                    action: "notification_failed",
                    state_transition: None,
                    success: false,
                    message: &err_msg,
                });
            }
        }

        if let Err(e) = self.notifier.bring_app_forward() {
            let err_msg = format!("Could not bring window forward: {e}");
            self.log_transition(ActivityEvent {
                now_ist,
                journey_id: Some(journey.id.clone()),
                job_id: Some(job.id.clone()),
                level: ActivityLevel::Warning,
                action: "foreground_failed",
                state_transition: None,
                success: false,
                message: &err_msg,
            });
        }

        // Abort safely if the user cancelled the job while notifications were running.
        if let Ok(Some(current)) = self.storage.get_schedule_job(&job.id) {
            if current.status != ScheduleStatus::Preparing {
                self.log_transition(ActivityEvent {
                    now_ist,
                    journey_id: Some(journey.id),
                    job_id: Some(job.id.clone()),
                    level: ActivityLevel::Warning,
                    action: "preparation_aborted_cancelled",
                    state_transition: Some("Preparing -> Cancelled"),
                    success: false,
                    message: "Preparation aborted before opening IRCTC because job was cancelled.",
                });
                return;
            }
        }

        match self.opener.open_official_irctc() {
            Ok(()) => {
                // Record BrowserReady -> ActionNeeded transition deterministically
                let _ = self.storage.finish_preparation_if_still_preparing(
                    &job.id,
                    ScheduleStatus::BrowserReady,
                    None,
                    Some(now_ist.to_rfc3339()),
                    now_ms,
                );
                let _ = self.storage.update_job_status(
                    &job.id,
                    ScheduleStatus::ActionNeeded,
                    None,
                    Some(now_ist.to_rfc3339()),
                    now_ms,
                );
                let msg = if is_late_manual {
                    format!(
                        "Late preparation opened official IRCTC page for {} ({}). User action required.",
                        journey.train_number, journey.train_name
                    )
                } else {
                    format!(
                        "Official IRCTC page opened for {} ({}). User action required for login/CAPTCHA/payment.",
                        journey.train_number, journey.train_name
                    )
                };
                self.log_transition(ActivityEvent {
                    now_ist,
                    journey_id: Some(journey.id.clone()),
                    job_id: Some(job.id.clone()),
                    level: ActivityLevel::Success,
                    action: "browser_launch_succeeded",
                    state_transition: Some("Preparing -> BrowserReady -> ActionNeeded"),
                    success: true,
                    message: &msg,
                });
                self.log_transition(ActivityEvent {
                    now_ist,
                    journey_id: Some(journey.id),
                    job_id: Some(job.id.clone()),
                    level: ActivityLevel::Info,
                    action: "preparation_completed",
                    state_transition: Some("BrowserReady -> ActionNeeded"),
                    success: true,
                    message: "Preparation completed; awaiting user login, CAPTCHA, and payment on IRCTC.",
                });
                self.notifier.emit_update(AutomationEventPayload {
                    kind: "actionNeeded".to_string(),
                    job_id: Some(job.id.clone()),
                    message: msg,
                });
            }
            Err(e) => {
                let reason = format!("Failed to open official IRCTC URL: {e}");
                let transitioned = self
                    .storage
                    .finish_preparation_if_still_preparing(
                        &job.id,
                        ScheduleStatus::Failed,
                        Some(reason.clone()),
                        Some(now_ist.to_rfc3339()),
                        now_ms,
                    )
                    .unwrap_or(false);
                if !transitioned {
                    return;
                }
                self.log_transition(ActivityEvent {
                    now_ist,
                    journey_id: Some(journey.id),
                    job_id: Some(job.id.clone()),
                    level: ActivityLevel::Error,
                    action: "open_url_failed",
                    state_transition: Some("Preparing -> Failed"),
                    success: false,
                    message: &reason,
                });
                self.maybe_notify("TatkalX: Browser Launch Failed", &reason);
                self.notifier.emit_update(AutomationEventPayload {
                    kind: "failed".to_string(),
                    job_id: Some(job.id.clone()),
                    message: reason,
                });
            }
        }
    }

    pub fn cancel_job(&self, job_id: &str) -> Result<(), String> {
        let now = ist_now();
        let job = self
            .storage
            .get_schedule_job(job_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Scheduled job not found.".to_string())?;

        self.storage
            .update_job_status(
                job_id,
                ScheduleStatus::Cancelled,
                Some("Cancelled by user.".to_string()),
                None,
                now.timestamp_millis(),
            )
            .map_err(|e| e.to_string())?;

        self.log_transition(ActivityEvent {
            now_ist: now,
            journey_id: Some(job.journey_id),
            job_id: Some(job.id),
            level: ActivityLevel::Warning,
            action: "job_cancelled",
            state_transition: Some("Active -> Cancelled"),
            success: true,
            message: "Scheduled automation cancelled by user.",
        });
        self.maybe_notify(
            "TatkalX: Schedule Cancelled",
            "Scheduled automation was cancelled by user.",
        );
        self.notifier.emit_update(AutomationEventPayload {
            kind: "cancelled".to_string(),
            job_id: Some(job_id.to_string()),
            message: "Job cancelled".to_string(),
        });
        self.notify_change();
        Ok(())
    }

    pub fn complete_job(&self, job_id: &str) -> Result<(), String> {
        let now = ist_now();
        let job = self
            .storage
            .get_schedule_job(job_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Scheduled job not found.".to_string())?;

        self.storage
            .update_job_status(
                job_id,
                ScheduleStatus::Completed,
                None,
                None,
                now.timestamp_millis(),
            )
            .map_err(|e| e.to_string())?;

        self.log_activity(
            now,
            Some(job.journey_id),
            Some(job.id),
            ActivityLevel::Success,
            "job_completed",
            "User marked TatkalX preparation workflow as finished (not an IRCTC booking confirmation).",
        );
        self.notifier.emit_update(AutomationEventPayload {
            kind: "completed".to_string(),
            job_id: Some(job_id.to_string()),
            message: "Job completed".to_string(),
        });
        Ok(())
    }

    pub fn run_late_preparation(&self, job_id: &str) -> Result<(), String> {
        let now = ist_now();
        let job = self
            .storage
            .get_schedule_job(job_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Scheduled job not found.".to_string())?;

        if job.status != ScheduleStatus::Missed && job.status != ScheduleStatus::Failed {
            return Err(
                "Late preparation is only available for Missed or Failed jobs.".to_string(),
            );
        }

        self.log_activity(
            now,
            Some(job.journey_id.clone()),
            Some(job.id.clone()),
            ActivityLevel::Info,
            "late_preparation_requested",
            "User explicitly triggered late preparation for missed/failed schedule.",
        );
        self.execute_claimed_preparation(&job, now, true);
        Ok(())
    }

    fn next_wait_duration(&self, now_ist: DateTime<Tz>) -> Duration {
        let now_ms = now_ist.timestamp_millis();
        let Ok(jobs) = self.storage.list_schedule_jobs() else {
            return MAX_MONOTONIC_WAIT;
        };

        let next_ms = jobs
            .into_iter()
            .filter(|j| j.status == ScheduleStatus::Scheduled)
            .map(|j| j.trigger_timestamp_ms)
            .min();

        match next_ms {
            Some(target_ms) if target_ms > now_ms => {
                let diff_ms = (target_ms - now_ms) as u64;
                Duration::from_millis(diff_ms).min(MAX_MONOTONIC_WAIT)
            }
            Some(_) => Duration::from_secs(1),
            None => MAX_MONOTONIC_WAIT,
        }
    }

    pub fn notifications_enabled(&self) -> bool {
        self.storage
            .get_bool_setting(SETTING_NOTIFICATIONS_ENABLED, true)
            .unwrap_or(true)
    }

    fn maybe_notify(&self, title: &str, body: &str) {
        if self.notifications_enabled() {
            let _ = self.notifier.notify_preparation(title, body);
        }
    }

    pub fn duplicate_journey(&self, journey_id: &str) -> Result<Journey, String> {
        let orig = self
            .storage
            .get_journey(journey_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Journey not found.".to_string())?;

        let now = ist_now();
        let copy_label = if orig.label.trim().is_empty() {
            format!("{} Copy", orig.train_number)
        } else {
            format!("{} (Copy)", orig.label.trim())
        };

        let duplicated = Journey {
            id: Uuid::new_v4().to_string(),
            label: copy_label,
            train_number: orig.train_number,
            train_name: orig.train_name,
            from: orig.from,
            to: orig.to,
            journey_date: orig.journey_date,
            origin_departure_date: orig.origin_departure_date,
            origin_departure_time: orig.origin_departure_time,
            boarding_station: orig.boarding_station,
            boarding_date: orig.boarding_date,
            origin_date_confirmed: false,
            route_confirmed: false,
            travel_class: orig.travel_class,
            passengers: orig
                .passengers
                .into_iter()
                .map(|mut p| {
                    p.id = Uuid::new_v4().to_string();
                    p
                })
                .collect(),
            automatic_mode: false,
            lead_time_minutes: orig.lead_time_minutes,
            created_at: now.timestamp_millis(),
        };

        self.save_journey_and_schedule(&duplicated)?;
        Ok(duplicated)
    }

    pub fn open_official_irctc_manual(&self) -> Result<(), String> {
        let now = ist_now();
        match self.opener.open_official_irctc() {
            Ok(()) => {
                self.log_transition(ActivityEvent {
                    now_ist: now,
                    journey_id: None,
                    job_id: None,
                    level: ActivityLevel::Success,
                    action: "manual_irctc_launch",
                    state_transition: None,
                    success: true,
                    message: "User opened official IRCTC train-search page manually.",
                });
                Ok(())
            }
            Err(e) => {
                let msg = e.to_string();
                self.log_transition(ActivityEvent {
                    now_ist: now,
                    journey_id: None,
                    job_id: None,
                    level: ActivityLevel::Error,
                    action: "manual_irctc_launch_failed",
                    state_transition: None,
                    success: false,
                    message: &msg,
                });
                Err(msg)
            }
        }
    }

    fn log_activity(
        &self,
        now_ist: DateTime<Tz>,
        journey_id: Option<String>,
        job_id: Option<String>,
        level: ActivityLevel,
        action: &str,
        message: &str,
    ) {
        self.record_activity(ActivityEvent {
            now_ist,
            journey_id,
            job_id,
            level,
            action,
            state_transition: None,
            success: level != ActivityLevel::Error,
            message,
        });
    }

    fn log_transition(&self, event: ActivityEvent<'_>) {
        self.record_activity(event);
    }

    fn record_activity(&self, event: ActivityEvent<'_>) {
        let entry = ActivityEntry {
            id: Uuid::new_v4().to_string(),
            timestamp_ist: event.now_ist.to_rfc3339(),
            timestamp_ms: event.now_ist.timestamp_millis(),
            journey_id: event.journey_id,
            job_id: event.job_id,
            level: event.level,
            action: event.action.to_string(),
            state_transition: event.state_transition.map(str::to_string),
            success: event.success,
            message: event.message.to_string(),
        };
        let _ = self.storage.insert_activity(&entry);
    }

    pub fn parse_ist_rfc3339(s: &str) -> Option<DateTime<Tz>> {
        DateTime::parse_from_rfc3339(s)
            .ok()
            .map(|dt| dt.with_timezone(&Kolkata))
    }

    pub fn ist_from_ymdhms(
        y: i32,
        m: u32,
        d: u32,
        hh: u32,
        mm: u32,
        ss: u32,
    ) -> Option<DateTime<Tz>> {
        Kolkata.with_ymd_and_hms(y, m, d, hh, mm, ss).single()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::BrowserError;
    use crate::journey::{Gender, Passenger, TravelClass};
    use crate::notifications::NotificationError;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct MockNotifier {
        fail_notify: bool,
        notify_count: AtomicUsize,
        foreground_count: AtomicUsize,
    }

    impl MockNotifier {
        fn new(fail_notify: bool) -> Self {
            Self {
                fail_notify,
                notify_count: AtomicUsize::new(0),
                foreground_count: AtomicUsize::new(0),
            }
        }
    }

    impl Notifier for MockNotifier {
        fn notify_preparation(&self, _title: &str, _body: &str) -> Result<(), NotificationError> {
            self.notify_count.fetch_add(1, Ordering::SeqCst);
            if self.fail_notify {
                Err(NotificationError::SendFailed {
                    reason: "OS toast disabled".to_string(),
                })
            } else {
                Ok(())
            }
        }

        fn bring_app_forward(&self) -> Result<(), NotificationError> {
            self.foreground_count.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn emit_update(&self, _payload: AutomationEventPayload) {}
    }

    struct MockOpener {
        fail_open: bool,
        open_count: AtomicUsize,
    }

    impl MockOpener {
        fn new(fail_open: bool) -> Self {
            Self {
                fail_open,
                open_count: AtomicUsize::new(0),
            }
        }
    }

    impl UrlOpener for MockOpener {
        fn open_official_irctc(&self) -> Result<(), BrowserError> {
            self.open_count.fetch_add(1, Ordering::SeqCst);
            if self.fail_open {
                Err(BrowserError::OpenFailed {
                    reason: "No default browser".to_string(),
                })
            } else {
                Ok(())
            }
        }
    }

    fn test_journey() -> Journey {
        Journey {
            id: "j-sched-1".to_string(),
            label: "Morning".to_string(),
            train_number: "12301".to_string(),
            train_name: "Rajdhani".to_string(),
            from: "HWH".to_string(),
            to: "NDLS".to_string(),
            journey_date: "2027-03-10".to_string(),
            origin_departure_date: Some("2027-03-10".to_string()),
            origin_departure_time: Some("16:55".to_string()),
            boarding_station: None,
            boarding_date: None,
            origin_date_confirmed: true,
            route_confirmed: true,
            travel_class: TravelClass::ThirdAc,
            passengers: vec![Passenger {
                id: "p1".to_string(),
                name: "Test".to_string(),
                age: 30,
                gender: Gender::Male,
                berth: "Lower".to_string(),
            }],
            automatic_mode: true,
            lead_time_minutes: 10,
            created_at: 1700000000000,
        }
    }

    #[test]
    fn triggers_once_and_prevents_duplicate_execution() {
        let storage = Storage::open_in_memory().expect("db");
        let j = test_journey();
        storage.upsert_journey(&j).expect("save journey");

        let created_at = SchedulerService::ist_from_ymdhms(2027, 3, 8, 12, 0, 0).unwrap();
        let job = build_schedule_job(&j, created_at).expect("job");
        storage.upsert_schedule_job(&job).expect("save job");

        let notifier = Arc::new(MockNotifier::new(false));
        let opener = Arc::new(MockOpener::new(false));
        let svc = SchedulerService::new(storage.clone(), notifier.clone(), opener.clone());

        // Before trigger (09:49:00 IST) -> still Scheduled
        let before = SchedulerService::ist_from_ymdhms(2027, 3, 9, 9, 49, 0).unwrap();
        svc.tick_at(before);
        assert_eq!(opener.open_count.load(Ordering::SeqCst), 0);

        // At trigger (09:50:00 IST) -> triggers once and transitions to ActionNeeded
        let at_trigger = SchedulerService::ist_from_ymdhms(2027, 3, 9, 9, 50, 0).unwrap();
        svc.tick_at(at_trigger);
        svc.tick_at(at_trigger); // second tick must NOT duplicate!

        assert_eq!(opener.open_count.load(Ordering::SeqCst), 1);
        assert_eq!(notifier.notify_count.load(Ordering::SeqCst), 1);
        let updated = storage.get_schedule_job(&job.id).unwrap().unwrap();
        assert_eq!(updated.status, ScheduleStatus::ActionNeeded);
    }

    #[test]
    fn marks_missed_after_opening_window_and_recovers_on_restart() {
        let storage = Storage::open_in_memory().expect("db");
        let j = test_journey();
        storage.upsert_journey(&j).expect("save journey");

        let created_at = SchedulerService::ist_from_ymdhms(2027, 3, 8, 12, 0, 0).unwrap();
        let mut job = build_schedule_job(&j, created_at).expect("job");
        job.status = ScheduleStatus::Preparing; // simulate crash mid-prep
        storage.upsert_schedule_job(&job).expect("save job");

        let notifier = Arc::new(MockNotifier::new(false));
        let opener = Arc::new(MockOpener::new(false));
        let svc = SchedulerService::new(storage.clone(), notifier, opener.clone());

        let restart_time = SchedulerService::ist_from_ymdhms(2027, 3, 9, 10, 5, 0).unwrap();
        svc.recover_on_startup_at(restart_time);

        let recovered = storage.get_schedule_job(&job.id).unwrap().unwrap();
        assert_eq!(recovered.status, ScheduleStatus::Missed);
        assert_eq!(opener.open_count.load(Ordering::SeqCst), 0);

        // Explicit user late preparation works
        svc.run_late_preparation(&job.id).expect("late prep");
        assert_eq!(opener.open_count.load(Ordering::SeqCst), 1);
        let after_late = storage.get_schedule_job(&job.id).unwrap().unwrap();
        assert_eq!(after_late.status, ScheduleStatus::ActionNeeded);
    }

    #[test]
    fn handles_pause_all_and_notification_or_open_url_failures() {
        let storage = Storage::open_in_memory().expect("db");
        let j = test_journey();
        storage.upsert_journey(&j).expect("save journey");
        let created_at = SchedulerService::ist_from_ymdhms(2027, 3, 8, 12, 0, 0).unwrap();
        let job = build_schedule_job(&j, created_at).expect("job");
        storage.upsert_schedule_job(&job).expect("save job");

        let notifier = Arc::new(MockNotifier::new(true)); // notification fails
        let opener = Arc::new(MockOpener::new(true)); // open url fails
        let svc = SchedulerService::new(storage.clone(), notifier, opener.clone());

        svc.set_paused(true).expect("pause");
        let at_trigger = SchedulerService::ist_from_ymdhms(2027, 3, 9, 9, 50, 0).unwrap();
        svc.tick_at(at_trigger);
        assert_eq!(opener.open_count.load(Ordering::SeqCst), 0);

        svc.set_paused(false).expect("resume");
        svc.tick_at(at_trigger);
        assert_eq!(opener.open_count.load(Ordering::SeqCst), 1);

        let failed_job = storage.get_schedule_job(&job.id).unwrap().unwrap();
        assert_eq!(failed_job.status, ScheduleStatus::Failed);
        assert!(failed_job.last_error.is_some());

        let logs = storage.list_activity(10).expect("logs");
        assert!(logs.iter().any(|l| l.action == "notification_failed"));
        assert!(logs.iter().any(|l| l.action == "open_url_failed"));
    }

    #[test]
    fn persists_across_restart_and_never_executes_missed_job() {
        let db_path =
            std::env::temp_dir().join(format!("tatkalx_restart_{}.sqlite3", uuid::Uuid::new_v4()));
        let j = test_journey();
        let created_at = SchedulerService::ist_from_ymdhms(2027, 3, 8, 12, 0, 0).unwrap();
        let job = build_schedule_job(&j, created_at).expect("job");

        {
            let storage = Storage::open(&db_path).expect("open db");
            storage.upsert_journey(&j).expect("save journey");
            storage.upsert_schedule_job(&job).expect("save job");
        }

        // Simulate app restart after the 10:00 AM IST opening window has passed
        let opener = Arc::new(MockOpener::new(false));
        let notifier = Arc::new(MockNotifier::new(false));
        {
            let storage = Storage::open(&db_path).expect("reopen db");
            let svc = SchedulerService::new(storage.clone(), notifier, opener.clone());
            let after_opening = SchedulerService::ist_from_ymdhms(2027, 3, 9, 10, 5, 0).unwrap();
            svc.recover_on_startup_at(after_opening);
            svc.tick_at(after_opening);

            let recovered = storage.get_schedule_job(&job.id).unwrap().unwrap();
            assert_eq!(recovered.status, ScheduleStatus::Missed);
            assert_eq!(opener.open_count.load(Ordering::SeqCst), 0);

            let logs = storage.list_activity(10).expect("logs");
            assert!(logs.iter().any(|l| l.action == "startup_recovery_missed"));
        }

        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(db_path.with_extension("sqlite3-wal"));
        let _ = std::fs::remove_file(db_path.with_extension("sqlite3-shm"));
    }

    #[tokio::test]
    async fn background_scheduler_wait_and_trigger_works_without_ui() {
        let storage = Storage::open_in_memory().expect("db");
        let j = test_journey();
        storage.upsert_journey(&j).expect("save journey");
        let created_at = SchedulerService::ist_from_ymdhms(2027, 3, 8, 12, 0, 0).unwrap();
        let job = build_schedule_job(&j, created_at).expect("job");
        storage.upsert_schedule_job(&job).expect("save job");

        let notifier = Arc::new(MockNotifier::new(false));
        let opener = Arc::new(MockOpener::new(false));
        let svc = SchedulerService::new(storage.clone(), notifier.clone(), opener.clone());

        let before = SchedulerService::ist_from_ymdhms(2027, 3, 9, 9, 45, 0).unwrap();
        assert_eq!(svc.next_wait_duration(before), MAX_MONOTONIC_WAIT);

        let svc_bg = svc.clone();
        let handle = tokio::spawn(async move {
            let due = SchedulerService::ist_from_ymdhms(2027, 3, 9, 9, 50, 0).unwrap();
            svc_bg.tick_at(due);
        });
        handle.await.expect("background task");

        assert_eq!(opener.open_count.load(Ordering::SeqCst), 1);
        assert_eq!(notifier.foreground_count.load(Ordering::SeqCst), 1);
    }

    struct MockClock {
        now: Mutex<DateTime<Tz>>,
    }

    impl MockClock {
        fn new(initial: DateTime<Tz>) -> Self {
            Self {
                now: Mutex::new(initial),
            }
        }

        fn set(&self, next: DateTime<Tz>) {
            if let Ok(mut g) = self.now.lock() {
                *g = next;
            }
        }
    }

    impl Clock for MockClock {
        fn now_ist(&self) -> DateTime<Tz> {
            *self.now.lock().expect("mock clock lock")
        }
    }

    struct CancellingNotifier {
        storage: Storage,
        job_id: String,
    }

    impl Notifier for CancellingNotifier {
        fn notify_preparation(&self, _title: &str, _body: &str) -> Result<(), NotificationError> {
            // Simulate user clicking Emergency Cancel while preparation is in flight
            let _ = self.storage.update_job_status(
                &self.job_id,
                ScheduleStatus::Cancelled,
                Some("Cancelled by user during preparation.".to_string()),
                None,
                1700000000000,
            );
            Ok(())
        }

        fn bring_app_forward(&self) -> Result<(), NotificationError> {
            Ok(())
        }

        fn emit_update(&self, _payload: AutomationEventPayload) {}
    }

    #[test]
    fn cancel_during_preparation_aborts_open_and_stays_cancelled() {
        let storage = Storage::open_in_memory().expect("db");
        let j = test_journey();
        storage.upsert_journey(&j).expect("save journey");
        let created_at = SchedulerService::ist_from_ymdhms(2027, 3, 8, 12, 0, 0).unwrap();
        let job = build_schedule_job(&j, created_at).expect("job");
        storage.upsert_schedule_job(&job).expect("save job");

        let notifier = Arc::new(CancellingNotifier {
            storage: storage.clone(),
            job_id: job.id.clone(),
        });
        let opener = Arc::new(MockOpener::new(false));
        let svc = SchedulerService::new(storage.clone(), notifier, opener.clone());

        let at_trigger = SchedulerService::ist_from_ymdhms(2027, 3, 9, 9, 50, 0).unwrap();
        svc.tick_at(at_trigger);

        assert_eq!(opener.open_count.load(Ordering::SeqCst), 0);
        let final_job = storage.get_schedule_job(&job.id).unwrap().unwrap();
        assert_eq!(final_job.status, ScheduleStatus::Cancelled);

        let logs = storage.list_activity(10).expect("logs");
        assert!(logs
            .iter()
            .any(|l| l.action == "preparation_aborted_cancelled"));
    }

    #[test]
    fn detects_clock_jumps_and_preserves_idempotency_across_restart() {
        let db_path = std::env::temp_dir().join(format!(
            "tatkalx_clock_idem_{}.sqlite3",
            uuid::Uuid::new_v4()
        ));
        let j = test_journey();
        let created_at = SchedulerService::ist_from_ymdhms(2027, 3, 8, 12, 0, 0).unwrap();
        let job = build_schedule_job(&j, created_at).expect("job");

        let opener = Arc::new(MockOpener::new(false));
        let notifier = Arc::new(MockNotifier::new(false));
        let clock = Arc::new(MockClock::new(
            SchedulerService::ist_from_ymdhms(2027, 3, 9, 9, 45, 0).unwrap(),
        ));

        {
            let storage = Storage::open(&db_path).expect("open db");
            storage.upsert_journey(&j).expect("save journey");
            storage.upsert_schedule_job(&job).expect("save job");

            let svc = SchedulerService::with_clock(
                storage.clone(),
                notifier.clone(),
                opener.clone(),
                clock.clone(),
            );
            svc.tick_at(clock.now_ist());

            // Backward clock jump (1 minute back)
            clock.set(SchedulerService::ist_from_ymdhms(2027, 3, 9, 9, 44, 0).unwrap());
            svc.tick_at(clock.now_ist());
            assert_eq!(opener.open_count.load(Ordering::SeqCst), 0);

            // Forward clock jump to trigger time (9:50 AM IST)
            clock.set(SchedulerService::ist_from_ymdhms(2027, 3, 9, 9, 50, 0).unwrap());
            svc.tick_at(clock.now_ist());
            assert_eq!(opener.open_count.load(Ordering::SeqCst), 1);

            let logs = storage.list_activity(20).expect("logs");
            assert!(logs.iter().any(|l| l.action == "clock_jump_backward"));
            assert!(logs.iter().any(|l| l.action == "sleep_wake_or_clock_jump"));
        }

        // Simulate restart with fresh Storage & SchedulerService; must NOT re-trigger
        {
            let storage = Storage::open(&db_path).expect("reopen db");
            let svc = SchedulerService::with_clock(
                storage.clone(),
                notifier,
                opener.clone(),
                clock.clone(),
            );
            svc.recover_on_startup_at(clock.now_ist());
            svc.tick_at(clock.now_ist());
            assert_eq!(opener.open_count.load(Ordering::SeqCst), 1);
        }

        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(db_path.with_extension("sqlite3-wal"));
        let _ = std::fs::remove_file(db_path.with_extension("sqlite3-shm"));
    }

    #[test]
    fn successful_preparation_logs_transitions_and_never_logs_pii() {
        let storage = Storage::open_in_memory().expect("db");
        let mut j = test_journey();
        j.passengers[0].name = "Sensitive Passenger Name".to_string();
        let notifier = Arc::new(MockNotifier::new(false));
        let opener = Arc::new(MockOpener::new(false));
        let svc = SchedulerService::new(storage.clone(), notifier.clone(), opener.clone());

        svc.save_journey_and_schedule(&j)
            .expect("save and schedule");

        let at_trigger = SchedulerService::ist_from_ymdhms(2027, 3, 9, 9, 50, 0).unwrap();
        svc.tick_at(at_trigger);

        assert_eq!(opener.open_count.load(Ordering::SeqCst), 1);
        assert!(notifier.notify_count.load(Ordering::SeqCst) >= 2);

        let logs = storage.list_activity(20).expect("logs");
        assert!(logs.iter().any(|l| {
            l.action == "schedule_armed"
                && l.state_transition.as_deref() == Some("Ready -> Scheduled")
                && l.success
        }));
        assert!(logs.iter().any(|l| {
            l.action == "preparation_started"
                && l.state_transition.as_deref() == Some("Scheduled -> Preparing")
        }));
        assert!(logs.iter().any(|l| {
            l.action == "browser_launch_succeeded"
                && l.state_transition.as_deref()
                    == Some("Preparing -> BrowserReady -> ActionNeeded")
                && l.success
        }));
        // Ensure passenger PII is never written to activity_log
        assert!(logs
            .iter()
            .all(|l| !l.message.contains("Sensitive Passenger Name")));
    }

    #[test]
    fn manual_irctc_open_logs_outcome_and_suppresses_duplicate_launch() {
        use crate::browser::GuardedUrlOpener;
        let storage = Storage::open_in_memory().expect("db");
        let notifier = Arc::new(MockNotifier::new(false));
        let inner_opener = MockOpener::new(false);
        let guarded = Arc::new(GuardedUrlOpener::with_cooldown(
            inner_opener,
            Duration::from_secs(60),
        ));
        let svc = SchedulerService::new(storage.clone(), notifier, guarded);

        assert!(svc.open_official_irctc_manual().is_ok());
        assert!(svc.open_official_irctc_manual().is_err());

        let logs = storage.list_activity(10).expect("logs");
        assert!(logs
            .iter()
            .any(|l| l.action == "manual_irctc_launch" && l.success));
        assert!(logs
            .iter()
            .any(|l| l.action == "manual_irctc_launch_failed" && !l.success));
    }

    #[test]
    fn browser_ready_on_restart_recovers_to_action_needed_without_duplicate_launch() {
        let db_path = std::env::temp_dir().join(format!(
            "tatkalx_browser_ready_restart_{}.sqlite3",
            uuid::Uuid::new_v4()
        ));
        let j = test_journey();
        let created_at = SchedulerService::ist_from_ymdhms(2027, 3, 8, 12, 0, 0).unwrap();
        let mut job = build_schedule_job(&j, created_at).expect("job");
        job.status = ScheduleStatus::BrowserReady;
        job.triggered_at = Some("2027-03-09T09:50:00+05:30".to_string());

        {
            let storage = Storage::open(&db_path).expect("open db");
            storage.upsert_journey(&j).expect("save journey");
            storage.upsert_schedule_job(&job).expect("save job");
        }

        let opener = Arc::new(MockOpener::new(false));
        let notifier = Arc::new(MockNotifier::new(false));
        {
            let storage = Storage::open(&db_path).expect("reopen db");
            let svc = SchedulerService::new(storage.clone(), notifier, opener.clone());
            let after_restart = SchedulerService::ist_from_ymdhms(2027, 3, 9, 9, 52, 0).unwrap();
            svc.recover_on_startup_at(after_restart);
            svc.tick_at(after_restart);

            let recovered = storage.get_schedule_job(&job.id).unwrap().unwrap();
            assert_eq!(recovered.status, ScheduleStatus::ActionNeeded);
            assert_eq!(opener.open_count.load(Ordering::SeqCst), 0);

            let logs = storage.list_activity(10).expect("logs");
            assert!(logs.iter().any(|l| {
                l.action == "startup_recovery_browser_ready"
                    && l.state_transition.as_deref() == Some("BrowserReady -> ActionNeeded")
                    && l.success
            }));
        }

        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(db_path.with_extension("sqlite3-wal"));
        let _ = std::fs::remove_file(db_path.with_extension("sqlite3-shm"));
    }

    #[test]
    fn sleep_wake_past_opening_never_launches_late() {
        let storage = Storage::open_in_memory().expect("db");
        let j = test_journey();
        storage.upsert_journey(&j).expect("save journey");
        let created_at = SchedulerService::ist_from_ymdhms(2027, 3, 8, 12, 0, 0).unwrap();
        let job = build_schedule_job(&j, created_at).expect("job");
        storage.upsert_schedule_job(&job).expect("save job");

        let clock = Arc::new(MockClock::new(
            SchedulerService::ist_from_ymdhms(2027, 3, 9, 9, 45, 0).unwrap(),
        ));
        let opener = Arc::new(MockOpener::new(false));
        let notifier = Arc::new(MockNotifier::new(false));
        let svc =
            SchedulerService::with_clock(storage.clone(), notifier, opener.clone(), clock.clone());

        svc.tick_at(clock.now_ist());
        // Simulate system sleep past 10:00 AM IST opening window -> wake at 10:15 AM IST
        clock.set(SchedulerService::ist_from_ymdhms(2027, 3, 9, 10, 15, 0).unwrap());
        svc.tick_at(clock.now_ist());

        assert_eq!(opener.open_count.load(Ordering::SeqCst), 0);
        let updated = storage.get_schedule_job(&job.id).unwrap().unwrap();
        assert_eq!(updated.status, ScheduleStatus::Missed);
        let logs = storage.list_activity(10).expect("logs");
        assert!(logs.iter().any(|l| l.action == "sleep_wake_or_clock_jump"));
        assert!(logs.iter().any(|l| l.action == "job_missed" && !l.success));
    }

    #[test]
    fn notification_failure_does_not_prevent_browser_launch_or_scheduling() {
        let storage = Storage::open_in_memory().expect("db");
        let j = test_journey();
        let notifier = Arc::new(MockNotifier::new(true)); // all notifications fail
        let opener = Arc::new(MockOpener::new(false));
        let svc = SchedulerService::new(storage.clone(), notifier, opener.clone());

        svc.save_journey_and_schedule(&j)
            .expect("scheduling succeeds even if notification fails");
        let at_trigger = SchedulerService::ist_from_ymdhms(2027, 3, 9, 9, 50, 0).unwrap();
        svc.tick_at(at_trigger);

        assert_eq!(opener.open_count.load(Ordering::SeqCst), 1);
        let updated = storage
            .get_schedule_job(&format!("job-{}", j.id))
            .unwrap()
            .unwrap();
        assert_eq!(updated.status, ScheduleStatus::ActionNeeded);
    }

    #[test]
    fn duplicate_journey_creates_unarmed_copy_without_touching_original() {
        let storage = Storage::open_in_memory().expect("db");
        let orig = test_journey();
        let notifier = Arc::new(MockNotifier::new(false));
        let opener = Arc::new(MockOpener::new(false));
        let svc = SchedulerService::new(storage.clone(), notifier, opener);

        svc.save_journey_and_schedule(&orig).expect("save orig");
        let copy = svc.duplicate_journey(&orig.id).expect("duplicate");

        assert_ne!(copy.id, orig.id);
        assert!(copy.label.contains("(Copy)"));
        assert!(!copy.automatic_mode);
        assert!(!copy.origin_date_confirmed);
        assert!(!copy.route_confirmed);

        // Original remains armed & untouched
        let orig_job = storage
            .get_schedule_job(&format!("job-{}", orig.id))
            .unwrap()
            .unwrap();
        assert_eq!(orig_job.status, ScheduleStatus::Scheduled);
        let copy_job = storage
            .get_schedule_job(&format!("job-{}", copy.id))
            .unwrap()
            .unwrap();
        assert_eq!(copy_job.status, ScheduleStatus::Disabled);
    }

    #[test]
    fn notifications_disabled_setting_suppresses_os_toast_but_opens_browser() {
        let storage = Storage::open_in_memory().expect("db");
        storage
            .set_bool_setting(SETTING_NOTIFICATIONS_ENABLED, false)
            .expect("disable notifications");
        let j = test_journey();
        let notifier = Arc::new(MockNotifier::new(false));
        let opener = Arc::new(MockOpener::new(false));
        let svc = SchedulerService::new(storage.clone(), notifier.clone(), opener.clone());

        svc.save_journey_and_schedule(&j).expect("save");
        let at_trigger = SchedulerService::ist_from_ymdhms(2027, 3, 9, 9, 50, 0).unwrap();
        svc.tick_at(at_trigger);

        assert_eq!(notifier.notify_count.load(Ordering::SeqCst), 0);
        assert_eq!(opener.open_count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn readiness_updates_when_journey_is_edited() {
        use crate::journey::evaluate_journey_readiness;
        let mut j = test_journey();
        j.origin_date_confirmed = false;
        j.route_confirmed = false;
        assert!(!evaluate_journey_readiness(&j).is_ready);

        j.origin_date_confirmed = true;
        j.route_confirmed = true;
        assert!(evaluate_journey_readiness(&j).is_ready);
    }

    #[test]
    fn end_to_end_workflow_from_creation_to_preparation_and_manual_completion() {
        use crate::journey::evaluate_journey_readiness;

        let storage = Storage::open_in_memory().expect("db");
        let mut j = test_journey();
        assert!(evaluate_journey_readiness(&j).is_ready);
        j.automatic_mode = true;

        let notifier = Arc::new(MockNotifier::new(false));
        let opener = Arc::new(MockOpener::new(false));
        let svc = SchedulerService::new(storage.clone(), notifier.clone(), opener.clone());

        let job = svc.save_journey_and_schedule(&j).expect("schedule job");
        assert_eq!(job.status, ScheduleStatus::Scheduled);

        // Advance to trigger window (09:50 IST on 2027-03-09 for 10:00 AM AC Tatkal)
        let trigger_ist = SchedulerService::ist_from_ymdhms(2027, 3, 9, 9, 50, 0).unwrap();
        svc.tick_at(trigger_ist);

        assert_eq!(opener.open_count.load(Ordering::SeqCst), 1);
        let active = storage
            .get_schedule_job(&job.id)
            .unwrap()
            .expect("job exists");
        assert_eq!(active.status, ScheduleStatus::ActionNeeded);

        // User completes IRCTC login/CAPTCHA/OTP/payment manually and marks prep done
        svc.complete_job(&job.id).expect("complete prep");
        let finished = storage
            .get_schedule_job(&job.id)
            .unwrap()
            .expect("job exists");
        assert_eq!(finished.status, ScheduleStatus::Completed);

        // Verify activity logs contain no passenger PII
        let logs = storage.list_activity(50).expect("logs");
        assert!(!logs.is_empty());
        for entry in &logs {
            assert!(!entry.message.contains("Riya"));
            assert!(!entry.message.contains("Sen"));
        }
    }

    #[test]
    fn overlapping_schedules_execute_independently_without_corrupting_state() {
        let storage = Storage::open_in_memory().expect("db");
        let j1 = test_journey();
        let mut j2 = test_journey();
        j2.id = "j-sched-2".to_string();
        j2.train_number = "12951".to_string();
        j2.train_name = "Mumbai Rajdhani".to_string();
        j2.from = "MMCT".to_string();

        let notifier = Arc::new(MockNotifier::new(false));
        let opener = Arc::new(MockOpener::new(false));
        let svc = SchedulerService::new(storage.clone(), notifier, opener.clone());

        let job1 = svc.save_journey_and_schedule(&j1).expect("save j1");
        let job2 = svc.save_journey_and_schedule(&j2).expect("save j2");

        let trigger_ist = SchedulerService::ist_from_ymdhms(2027, 3, 9, 9, 50, 0).unwrap();
        svc.tick_at(trigger_ist);

        // Both jobs ran their preparation pass without corrupting each other
        assert_eq!(opener.open_count.load(Ordering::SeqCst), 2);
        let s1 = storage.get_schedule_job(&job1.id).unwrap().unwrap();
        let s2 = storage.get_schedule_job(&job2.id).unwrap().unwrap();
        assert_eq!(s1.status, ScheduleStatus::ActionNeeded);
        assert_eq!(s2.status, ScheduleStatus::ActionNeeded);
    }
}
