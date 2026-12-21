pub mod activity_log;
pub mod browser;
pub mod commands;
pub mod copilot;
pub mod journey;
pub mod native_host;
pub mod notifications;
pub mod schedule;
pub mod scheduler;
pub mod secure_store;
pub mod stations;
pub mod storage;
pub mod train_provider;

use std::sync::{Arc, Mutex};

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, WindowEvent};
use tauri_plugin_autostart::MacosLauncher;

use crate::browser::{GuardedUrlOpener, TauriUrlOpener};
use crate::commands::AppState;
use crate::notifications::TauriNotifier;
use crate::schedule::ScheduleStatus;
use crate::scheduler::{SchedulerService, SETTING_CLOSE_TO_TRAY, SETTING_START_MINIMIZED};
use crate::storage::Storage;
use crate::train_provider::ReferenceFixtureProvider;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            None,
        ))
        .setup(|app| {
            let app_data_dir = app.path().app_data_dir()?;
            let db_path = app_data_dir.join("tatkalx.sqlite3");
            let storage = Storage::open(&db_path)?;

            let notifier = Arc::new(TauriNotifier::new(app.handle().clone()));
            let opener = Arc::new(GuardedUrlOpener::new(TauriUrlOpener::new(
                app.handle().clone(),
            )));
            let train_provider = Arc::new(ReferenceFixtureProvider);
            let scheduler = SchedulerService::new(storage.clone(), notifier, opener.clone());
            let tray_pause_item = Arc::new(Mutex::new(None));

            scheduler.spawn_background_loop();

            let start_minimized = storage
                .get_bool_setting(SETTING_START_MINIMIZED, false)
                .unwrap_or(false);

            app.manage(AppState {
                storage,
                scheduler,
                opener,
                train_provider,
                tray_pause_item,
            });

            setup_tray(app)?;

            if start_minimized {
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.hide();
                }
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<AppState>();
                let close_to_tray = state
                    .storage
                    .get_bool_setting(SETTING_CLOSE_TO_TRAY, true)
                    .unwrap_or(true);
                let has_active_schedule = state
                    .storage
                    .list_schedule_jobs()
                    .map(|jobs| {
                        jobs.iter().any(|j| {
                            matches!(
                                j.status,
                                ScheduleStatus::Scheduled
                                    | ScheduleStatus::Preparing
                                    | ScheduleStatus::BrowserReady
                                    | ScheduleStatus::ActionNeeded
                            )
                        })
                    })
                    .unwrap_or(false);

                if close_to_tray && has_active_schedule {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_automation_snapshot,
            commands::save_journey,
            commands::delete_journey,
            commands::duplicate_journey,
            commands::update_app_settings,
            commands::import_legacy_journeys,
            commands::search_stations,
            commands::search_trains,
            commands::lookup_train,
            commands::validate_journey_route,
            commands::set_scheduler_paused,
            commands::cancel_schedule_job,
            commands::complete_schedule_job,
            commands::run_late_preparation,
            commands::open_official_irctc_now,
            commands::set_autostart_enabled,
            commands::hide_main_window,
            commands::quit_app,
            commands::create_database_backup,
            commands::list_database_backups,
            commands::restore_database_backup,
            commands::get_chrome_status,
            commands::open_irctc_in_chrome,
            commands::prepare_copilot_plan,
            commands::detect_booking_pnr,
            commands::save_booking_pnr,
            commands::delete_booking_pnr,
            commands::register_chrome_bridge,
            commands::unregister_chrome_bridge,
            commands::queue_bridge_journey_prep,
            commands::queue_bridge_passenger_prep,
        ])
        .run(tauri::generate_context!())
        .expect("error while running TatkalX");
}

fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    let show_item = MenuItem::with_id(app, "show", "Show TatkalX", true, None::<&str>)?;
    let initial_paused = app
        .state::<AppState>()
        .scheduler
        .is_paused()
        .unwrap_or(false);
    let toggle_pause_item = MenuItem::with_id(
        app,
        "toggle_pause",
        if initial_paused {
            "Resume Automation"
        } else {
            "Pause Automation"
        },
        true,
        None::<&str>,
    )?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit TatkalX", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show_item, &toggle_pause_item, &quit_item])?;

    let pause_item_handle = toggle_pause_item.clone();
    if let Ok(mut guard) = app.state::<AppState>().tray_pause_item.lock() {
        *guard = Some(toggle_pause_item.clone());
    }
    let mut builder = TrayIconBuilder::new()
        .menu(&menu)
        .tooltip("TatkalX — Journey Companion")
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "show" => {
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.show();
                    let _ = win.unminimize();
                    let _ = win.set_focus();
                }
            }
            "toggle_pause" => {
                let state = app.state::<AppState>();
                let paused = state.scheduler.is_paused().unwrap_or(false);
                let next_paused = !paused;
                if state.scheduler.set_paused(next_paused).is_ok() {
                    let _ = pause_item_handle.set_text(if next_paused {
                        "Resume Automation"
                    } else {
                        "Pause Automation"
                    });
                }
            }
            "quit" => {
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                if let Some(win) = tray.app_handle().get_webview_window("main") {
                    let _ = win.show();
                    let _ = win.unminimize();
                    let _ = win.set_focus();
                }
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder.build(app)?;
    Ok(())
}
