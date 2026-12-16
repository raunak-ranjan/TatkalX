use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;
use thiserror::Error;

pub const EVENT_AUTOMATION_UPDATED: &str = "tatkalx:automation-updated";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationEventPayload {
    pub kind: String,
    pub job_id: Option<String>,
    pub message: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum NotificationError {
    #[error("Desktop notification failed: {reason}")]
    SendFailed { reason: String },
}

pub trait Notifier: Send + Sync {
    fn notify_preparation(&self, title: &str, body: &str) -> Result<(), NotificationError>;
    fn bring_app_forward(&self) -> Result<(), NotificationError>;
    fn emit_update(&self, payload: AutomationEventPayload);
}

pub struct TauriNotifier {
    app: AppHandle,
}

impl TauriNotifier {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl Notifier for TauriNotifier {
    fn notify_preparation(&self, title: &str, body: &str) -> Result<(), NotificationError> {
        self.app
            .notification()
            .builder()
            .title(title)
            .body(body)
            .show()
            .map_err(|e| NotificationError::SendFailed {
                reason: e.to_string(),
            })
    }

    fn bring_app_forward(&self) -> Result<(), NotificationError> {
        if let Some(win) = self.app.get_webview_window("main") {
            let _ = win.show();
            let _ = win.unminimize();
            win.set_focus().map_err(|e| NotificationError::SendFailed {
                reason: format!("Could not focus main window: {e}"),
            })?;
        }
        Ok(())
    }

    fn emit_update(&self, payload: AutomationEventPayload) {
        let _ = self.app.emit(EVENT_AUTOMATION_UPDATED, payload);
    }
}
