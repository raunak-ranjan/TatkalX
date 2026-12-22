use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::menu::MenuItem;
use tauri::{AppHandle, Emitter, Manager, State, Wry};
use tauri_plugin_autostart::ManagerExt;

use crate::activity_log::{ActivityEntry, ActivityLevel};
use crate::browser::{
    detect_chrome_status, launch_irctc_in_existing_chrome, BrowserReadiness, ChromeStatus,
    UrlOpener,
};
use crate::copilot::{
    build_copilot_preparation_plan, build_pnr_record, detect_visible_pnr_from_confirmation_text,
    CopilotPreparationPlan, PnrDetectionResult, PnrRecord,
};
use crate::journey::{
    evaluate_journey_readiness, validate_journey, validate_journey_against_route, Journey,
    JourneyReadinessReport, RouteValidationReport, RouteValidationStatus,
};
use crate::native_host::{
    native_host_manifest_path, register_windows_native_host, unregister_windows_native_host,
    validate_extension_id, JourneyPrepPayload, NativeBridgeState, PassengerPrepItem,
    PassengerPrepPayload, PendingBridgeCommand,
};
use crate::schedule::{ist_now, ScheduleJob};
use crate::scheduler::{
    SchedulerService, SETTING_CLOSE_TO_TRAY, SETTING_NOTIFICATIONS_ENABLED, SETTING_START_MINIMIZED,
};
use crate::secure_store::protection_mode_label;
use crate::stations::{station_dataset_provenance, StationSearchResponse};
use crate::storage::{
    list_backups_in_dir, validate_backup_file, BackupMetadata, BackupSummary, RestoreSummary,
    Storage,
};
use crate::train_provider::{
    lookup_with_fallback, search_with_fallback, FreshnessStatus, ProviderMetadata,
    TrainDataProvider, TrainLookupResponse, TrainSearchQuery, TrainSearchResponse,
};

pub struct AppState {
    pub storage: Storage,
    pub scheduler: SchedulerService,
    pub opener: Arc<dyn UrlOpener>,
    pub train_provider: Arc<dyn TrainDataProvider>,
    pub tray_pause_item: Arc<Mutex<Option<MenuItem<Wry>>>>,
}

#[derive(Debug, Clone, serde::Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub notifications_enabled: bool,
    pub close_to_tray: bool,
    pub start_minimized: bool,
    pub autostart_enabled: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationSnapshot {
    pub journeys: Vec<Journey>,
    pub jobs: Vec<ScheduleJob>,
    pub readiness_reports: Vec<JourneyReadinessReport>,
    pub browser_readiness: BrowserReadiness,
    pub chrome_status: ChromeStatus,
    pub bridge_state: NativeBridgeState,
    pub provider_metadata: ProviderMetadata,
    pub pnr_records: Vec<PnrRecord>,
    pub activity_log: Vec<ActivityEntry>,
    pub paused: bool,
    pub protection_mode: String,
    pub autostart_enabled: bool,
    pub settings: AppSettings,
}

fn build_snapshot(app: &AppHandle, state: &AppState) -> Result<AutomationSnapshot, String> {
    let journeys = state.storage.list_journeys().map_err(|e| e.to_string())?;
    let readiness_reports = journeys.iter().map(evaluate_journey_readiness).collect();
    let jobs = state
        .storage
        .list_schedule_jobs()
        .map_err(|e| e.to_string())?;
    let activity_log = state
        .storage
        .list_activity(100)
        .map_err(|e| e.to_string())?;
    let paused = state.scheduler.is_paused().map_err(|e| e.to_string())?;
    let autostart_enabled = app.autolaunch().is_enabled().unwrap_or(false);
    let browser_readiness = state.opener.check_readiness();
    let chrome_status = detect_chrome_status();
    let mut bridge_state = state.storage.get_bridge_state().unwrap_or_default();
    if let Ok(app_dir) = app.path().app_data_dir() {
        bridge_state.host_registered = native_host_manifest_path(&app_dir).exists();
    }
    bridge_state.registered_extension_id = state
        .storage
        .get_setting("bridge_extension_id")
        .ok()
        .flatten();
    let provider_metadata = state.train_provider.metadata();
    let pnr_records = state
        .storage
        .list_pnr_records()
        .map_err(|e| e.to_string())?;
    let notifications_enabled = state
        .storage
        .get_bool_setting(SETTING_NOTIFICATIONS_ENABLED, true)
        .unwrap_or(true);
    let close_to_tray = state
        .storage
        .get_bool_setting(SETTING_CLOSE_TO_TRAY, true)
        .unwrap_or(true);
    let start_minimized = state
        .storage
        .get_bool_setting(SETTING_START_MINIMIZED, false)
        .unwrap_or(false);

    Ok(AutomationSnapshot {
        journeys,
        jobs,
        readiness_reports,
        browser_readiness,
        chrome_status,
        bridge_state,
        provider_metadata,
        pnr_records,
        activity_log,
        paused,
        protection_mode: protection_mode_label().to_string(),
        autostart_enabled,
        settings: AppSettings {
            notifications_enabled,
            close_to_tray,
            start_minimized,
            autostart_enabled,
        },
    })
}

#[tauri::command]
pub fn get_automation_snapshot(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AutomationSnapshot, String> {
    build_snapshot(&app, &state)
}

#[tauri::command]
pub fn save_journey(
    app: AppHandle,
    state: State<'_, AppState>,
    journey: Journey,
) -> Result<AutomationSnapshot, String> {
    if journey.automatic_mode {
        if let Ok(Some(route)) = state.train_provider.lookup_train(&journey.train_number) {
            validate_journey_against_route(&journey, &route).map_err(|e| e.to_string())?;
        }
    }
    state.scheduler.save_journey_and_schedule(&journey)?;
    build_snapshot(&app, &state)
}

#[tauri::command]
pub fn search_stations(
    state: State<'_, AppState>,
    query: String,
) -> Result<StationSearchResponse, String> {
    let results = state
        .storage
        .search_stations(&query, 12)
        .map_err(|e| e.to_string())?;
    Ok(StationSearchResponse {
        query,
        results,
        provenance: station_dataset_provenance(),
    })
}

#[tauri::command]
pub fn search_trains(
    state: State<'_, AppState>,
    query: TrainSearchQuery,
) -> Result<TrainSearchResponse, String> {
    Ok(search_with_fallback(state.train_provider.as_ref(), &query))
}

#[tauri::command]
pub fn lookup_train(
    state: State<'_, AppState>,
    train_number: String,
    force_refresh: Option<bool>,
) -> Result<TrainLookupResponse, String> {
    let bypass_cache = force_refresh.unwrap_or(false);
    if !bypass_cache {
        if let Ok(Some(mut cached)) = state.storage.get_cached_train_route(&train_number) {
            if cached.freshness == FreshnessStatus::Cached {
                cached.is_live = false;
                return Ok(TrainLookupResponse {
                    train_number: cached.train_number.clone(),
                    schedule: Some(cached),
                    provider_id: state.train_provider.provider_id().to_string(),
                    provider_name: state.train_provider.provider_name().to_string(),
                    is_live: false,
                    manual_fallback_required: false,
                    notice: "Loaded fresh cached route (click Refresh to re-query provider)."
                        .to_string(),
                });
            }
        }
    }
    let mut res = lookup_with_fallback(state.train_provider.as_ref(), &train_number);
    if let Some(ref schedule) = res.schedule {
        let _ = state.storage.cache_train_route(schedule);
    } else if res.manual_fallback_required {
        if let Ok(Some(mut cached)) = state.storage.get_cached_train_route(&train_number) {
            cached.is_live = false;
            let freshness = cached.freshness;
            res.schedule = Some(cached);
            res.manual_fallback_required = false;
            res.notice = if freshness == FreshnessStatus::Stale {
                "Provider unavailable; loaded stale cached route. Verify against official IRCTC."
                    .to_string()
            } else {
                "Provider unavailable; loaded cached route. Verify against official IRCTC."
                    .to_string()
            };
        }
    }
    Ok(res)
}

#[tauri::command]
pub fn validate_journey_route(
    state: State<'_, AppState>,
    journey: Journey,
) -> Result<RouteValidationReport, String> {
    validate_journey(&journey).map_err(|e| e.to_string())?;
    if let Ok(Some(route)) = state.train_provider.lookup_train(&journey.train_number) {
        return validate_journey_against_route(&journey, &route).map_err(|e| e.to_string());
    }
    if let Ok(Some(cached)) = state.storage.get_cached_train_route(&journey.train_number) {
        return validate_journey_against_route(&journey, &cached).map_err(|e| e.to_string());
    }
    let effective_boarding = journey
        .boarding_station
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| journey.from.trim())
        .to_uppercase();
    Ok(RouteValidationReport {
        status: RouteValidationStatus::Unverified,
        origin_station: journey.from.trim().to_uppercase(),
        effective_boarding_station: effective_boarding,
        destination_station: journey.to.trim().to_uppercase(),
        boarding_day_offset: 0,
        freshness: FreshnessStatus::Unverified,
        manual_confirmation_required: true,
        note: "No train route data available from provider; confirm route and originating departure date manually against IRCTC.".to_string(),
    })
}

#[tauri::command]
pub fn delete_journey(
    app: AppHandle,
    state: State<'_, AppState>,
    journey_id: String,
) -> Result<AutomationSnapshot, String> {
    state
        .storage
        .delete_journey(&journey_id)
        .map_err(|e| e.to_string())?;
    state.scheduler.notify_change();
    build_snapshot(&app, &state)
}

#[tauri::command]
pub fn duplicate_journey(
    app: AppHandle,
    state: State<'_, AppState>,
    journey_id: String,
) -> Result<AutomationSnapshot, String> {
    state.scheduler.duplicate_journey(&journey_id)?;
    build_snapshot(&app, &state)
}

#[tauri::command]
pub fn update_app_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    notifications_enabled: bool,
    close_to_tray: bool,
    start_minimized: bool,
) -> Result<AutomationSnapshot, String> {
    state
        .storage
        .set_bool_setting(SETTING_NOTIFICATIONS_ENABLED, notifications_enabled)
        .map_err(|e| e.to_string())?;
    state
        .storage
        .set_bool_setting(SETTING_CLOSE_TO_TRAY, close_to_tray)
        .map_err(|e| e.to_string())?;
    state
        .storage
        .set_bool_setting(SETTING_START_MINIMIZED, start_minimized)
        .map_err(|e| e.to_string())?;
    build_snapshot(&app, &state)
}

#[tauri::command]
pub fn import_legacy_journeys(
    app: AppHandle,
    state: State<'_, AppState>,
    journeys: Vec<Journey>,
) -> Result<AutomationSnapshot, String> {
    let existing = state.storage.list_journeys().map_err(|e| e.to_string())?;
    if existing.is_empty() {
        for j in journeys {
            if state.storage.upsert_journey(&j).is_ok() {
                let _ = state.scheduler.sync_journey_schedule(&j);
            }
        }
    }
    build_snapshot(&app, &state)
}

#[tauri::command]
pub fn set_scheduler_paused(
    app: AppHandle,
    state: State<'_, AppState>,
    paused: bool,
) -> Result<AutomationSnapshot, String> {
    state
        .scheduler
        .set_paused(paused)
        .map_err(|e| e.to_string())?;
    if let Ok(guard) = state.tray_pause_item.lock() {
        if let Some(ref item) = *guard {
            let _ = item.set_text(if paused {
                "Resume Automation"
            } else {
                "Pause Automation"
            });
        }
    }
    build_snapshot(&app, &state)
}

#[tauri::command]
pub fn cancel_schedule_job(
    app: AppHandle,
    state: State<'_, AppState>,
    job_id: String,
) -> Result<AutomationSnapshot, String> {
    state.scheduler.cancel_job(&job_id)?;
    build_snapshot(&app, &state)
}

#[tauri::command]
pub fn complete_schedule_job(
    app: AppHandle,
    state: State<'_, AppState>,
    job_id: String,
) -> Result<AutomationSnapshot, String> {
    state.scheduler.complete_job(&job_id)?;
    build_snapshot(&app, &state)
}

#[tauri::command]
pub fn run_late_preparation(
    app: AppHandle,
    state: State<'_, AppState>,
    job_id: String,
) -> Result<AutomationSnapshot, String> {
    state.scheduler.run_late_preparation(&job_id)?;
    build_snapshot(&app, &state)
}

#[tauri::command]
pub fn open_official_irctc_now(state: State<'_, AppState>) -> Result<(), String> {
    state.scheduler.open_official_irctc_manual()
}

#[tauri::command]
pub fn set_autostart_enabled(app: AppHandle, enabled: bool) -> Result<bool, String> {
    let manager = app.autolaunch();
    if enabled {
        manager.enable().map_err(|e| e.to_string())?;
    } else {
        manager.disable().map_err(|e| e.to_string())?;
    }
    manager.is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn hide_main_window(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("main") {
        win.hide().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn quit_app(app: AppHandle) {
    app.exit(0);
}

#[tauri::command]
pub fn get_chrome_status() -> ChromeStatus {
    detect_chrome_status()
}

#[tauri::command]
pub fn open_irctc_in_chrome(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ChromeStatus, String> {
    let now = ist_now();
    match launch_irctc_in_existing_chrome() {
        Ok(status) => {
            let _ = state.storage.insert_activity(&ActivityEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp_ist: now.to_rfc3339(),
                timestamp_ms: now.timestamp_millis(),
                journey_id: None,
                job_id: None,
                level: ActivityLevel::Success,
                action: "copilot_chrome_launched".into(),
                state_transition: None,
                success: true,
                message:
                    "Opened official IRCTC train-search page in existing Google Chrome profile."
                        .into(),
            });
            let _ = app.emit("tatkalx:automation-updated", ());
            Ok(status)
        }
        Err(err) => {
            let msg = err.to_string();
            let _ = state.storage.insert_activity(&ActivityEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp_ist: now.to_rfc3339(),
                timestamp_ms: now.timestamp_millis(),
                journey_id: None,
                job_id: None,
                level: ActivityLevel::Warning,
                action: "copilot_chrome_launch_failed".into(),
                state_transition: None,
                success: false,
                message: format!("Chrome launch unavailable: {msg}"),
            });
            let _ = app.emit("tatkalx:automation-updated", ());
            Err(msg)
        }
    }
}

#[tauri::command]
pub fn prepare_copilot_plan(
    state: State<'_, AppState>,
    journey_id: String,
) -> Result<CopilotPreparationPlan, String> {
    let journeys = state.storage.list_journeys().map_err(|e| e.to_string())?;
    let journey = journeys
        .into_iter()
        .find(|j| j.id == journey_id)
        .ok_or_else(|| "Selected journey not found.".to_string())?;
    Ok(build_copilot_preparation_plan(&journey))
}

#[tauri::command]
pub fn detect_booking_pnr(confirmation_text: String) -> PnrDetectionResult {
    detect_visible_pnr_from_confirmation_text(&confirmation_text)
}

#[tauri::command]
pub fn save_booking_pnr(
    app: AppHandle,
    state: State<'_, AppState>,
    journey_id: String,
    pnr_number: String,
    train_number: String,
    journey_date: String,
    status_note: String,
) -> Result<AutomationSnapshot, String> {
    let record = build_pnr_record(
        &journey_id,
        &pnr_number,
        &train_number,
        &journey_date,
        &status_note,
    )?;
    state
        .storage
        .save_pnr_record(&record)
        .map_err(|e| e.to_string())?;
    let _ = app.emit("tatkalx:automation-updated", ());
    build_snapshot(&app, &state)
}

#[tauri::command]
pub fn delete_booking_pnr(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<AutomationSnapshot, String> {
    state
        .storage
        .delete_pnr_record(&id)
        .map_err(|e| e.to_string())?;
    let _ = app.emit("tatkalx:automation-updated", ());
    build_snapshot(&app, &state)
}

#[tauri::command]
pub fn register_chrome_bridge(
    app: AppHandle,
    state: State<'_, AppState>,
    extension_id: String,
) -> Result<AutomationSnapshot, String> {
    let valid_id = validate_extension_id(&extension_id)?;
    let app_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let exe_path = std::env::current_exe().map_err(|e| e.to_string())?;
    let _ = register_windows_native_host(&app_dir, &exe_path, &valid_id)?;
    state
        .storage
        .set_setting("bridge_extension_id", &valid_id)
        .map_err(|e| e.to_string())?;
    let now = ist_now();
    let _ = state.storage.insert_activity(&ActivityEntry {
        id: uuid::Uuid::new_v4().to_string(),
        timestamp_ist: now.to_rfc3339(),
        timestamp_ms: now.timestamp_millis(),
        journey_id: None,
        job_id: None,
        level: ActivityLevel::Success,
        action: "bridge_host_registered".into(),
        state_transition: None,
        success: true,
        message: "Registered Chrome Native Messaging host (com.tatkalx.bridge).".into(),
    });
    let _ = app.emit("tatkalx:automation-updated", ());
    build_snapshot(&app, &state)
}

#[tauri::command]
pub fn unregister_chrome_bridge(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AutomationSnapshot, String> {
    let app_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    unregister_windows_native_host(&app_dir)?;
    let _ = state.storage.set_setting("bridge_extension_id", "");
    let _ = app.emit("tatkalx:automation-updated", ());
    build_snapshot(&app, &state)
}

#[tauri::command]
pub fn queue_bridge_journey_prep(
    app: AppHandle,
    state: State<'_, AppState>,
    journey_id: String,
) -> Result<AutomationSnapshot, String> {
    let journeys = state.storage.list_journeys().map_err(|e| e.to_string())?;
    let j = journeys
        .into_iter()
        .find(|item| item.id == journey_id)
        .ok_or_else(|| "Journey not found.".to_string())?;
    validate_journey(&j).map_err(|e| e.to_string())?;

    let effective_from = j
        .boarding_station
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&j.from)
        .to_string();
    let effective_date = j
        .boarding_date
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&j.journey_date)
        .to_string();

    let cmd = PendingBridgeCommand {
        command_id: uuid::Uuid::new_v4().to_string(),
        command_type: "PrepareJourney".into(),
        journey_prep: Some(JourneyPrepPayload {
            journey_id: j.id.clone(),
            from_station: effective_from,
            to_station: j.to.clone(),
            journey_date: effective_date,
            travel_class: serde_json::to_string(&j.travel_class)
                .unwrap_or_else(|_| "3A".into())
                .trim_matches('"')
                .to_string(),
            quota: Some("TATKAL".into()),
        }),
        passenger_prep: None,
    };
    state
        .storage
        .enqueue_bridge_command(&cmd)
        .map_err(|e| e.to_string())?;
    let _ = app.emit("tatkalx:automation-updated", ());
    build_snapshot(&app, &state)
}

#[tauri::command]
pub fn queue_bridge_passenger_prep(
    app: AppHandle,
    state: State<'_, AppState>,
    journey_id: String,
) -> Result<AutomationSnapshot, String> {
    let journeys = state.storage.list_journeys().map_err(|e| e.to_string())?;
    let j = journeys
        .into_iter()
        .find(|item| item.id == journey_id)
        .ok_or_else(|| "Journey not found.".to_string())?;
    validate_journey(&j).map_err(|e| e.to_string())?;

    let passengers = j
        .passengers
        .iter()
        .map(|p| PassengerPrepItem {
            name: p.name.clone(),
            age: p.age,
            gender: match p.gender {
                crate::journey::Gender::Male => "Male".into(),
                crate::journey::Gender::Female => "Female".into(),
                crate::journey::Gender::Transgender => "Transgender".into(),
            },
            berth: p.berth.clone(),
        })
        .collect();

    let cmd = PendingBridgeCommand {
        command_id: uuid::Uuid::new_v4().to_string(),
        command_type: "PreparePassengers".into(),
        journey_prep: None,
        passenger_prep: Some(PassengerPrepPayload {
            journey_id: j.id.clone(),
            passengers,
        }),
    };
    state
        .storage
        .enqueue_bridge_command(&cmd)
        .map_err(|e| e.to_string())?;
    let _ = app.emit("tatkalx:automation-updated", ());
    build_snapshot(&app, &state)
}

fn app_backups_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("backups");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn sanitize_backup_file_name(file_name: &str) -> Result<String, String> {
    let trimmed = file_name.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains(':')
        || !trimmed.ends_with(".sqlite3")
    {
        return Err("Invalid backup file name.".into());
    }
    Ok(trimmed.to_string())
}

#[tauri::command]
pub fn create_database_backup(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<BackupSummary, String> {
    let dir = app_backups_dir(&app)?;
    let file_name = format!(
        "tatkalx-backup-{}.sqlite3",
        ist_now().format("%Y%m%d-%H%M%S")
    );
    let dest = dir.join(file_name);
    let summary = state
        .storage
        .create_backup(&dest)
        .map_err(|e| e.to_string())?;
    let _ = app.emit("tatkalx:automation-updated", ());
    Ok(summary)
}

#[tauri::command]
pub fn list_database_backups(app: AppHandle) -> Result<Vec<BackupMetadata>, String> {
    let dir = app_backups_dir(&app)?;
    list_backups_in_dir(&dir).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn restore_database_backup(
    app: AppHandle,
    state: State<'_, AppState>,
    file_name: String,
) -> Result<(RestoreSummary, AutomationSnapshot), String> {
    let safe_name = sanitize_backup_file_name(&file_name)?;
    let dir = app_backups_dir(&app)?;
    let backup_path = dir.join(safe_name);
    let _ = validate_backup_file(&backup_path).map_err(|e| e.to_string())?;
    let summary = state
        .storage
        .restore_from_backup(&backup_path, &dir)
        .map_err(|e| e.to_string())?;
    state.scheduler.recover_on_startup_at(ist_now());
    state.scheduler.notify_change();
    let _ = app.emit("tatkalx:automation-updated", ());
    let snapshot = build_snapshot(&app, &state)?;
    Ok((summary, snapshot))
}

#[cfg(test)]
mod tests {
    use super::sanitize_backup_file_name;

    #[test]
    fn rejects_backup_path_traversal_and_invalid_filenames() {
        assert!(sanitize_backup_file_name("").is_err());
        assert!(sanitize_backup_file_name("../secret.sqlite3").is_err());
        assert!(sanitize_backup_file_name("..\\secret.sqlite3").is_err());
        assert!(sanitize_backup_file_name("dir/backup.sqlite3").is_err());
        assert!(sanitize_backup_file_name("C:\\temp\\backup.sqlite3").is_err());
        assert!(sanitize_backup_file_name("backup.txt").is_err());
        assert_eq!(
            sanitize_backup_file_name("tatkalx-backup-20261216-100000.sqlite3").unwrap(),
            "tatkalx-backup-20261216-100000.sqlite3"
        );
    }
}
