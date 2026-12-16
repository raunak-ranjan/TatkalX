use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActivityLevel {
    Info,
    Success,
    Warning,
    Error,
}

impl ActivityLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            ActivityLevel::Info => "info",
            ActivityLevel::Success => "success",
            ActivityLevel::Warning => "warning",
            ActivityLevel::Error => "error",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "success" => ActivityLevel::Success,
            "warning" => ActivityLevel::Warning,
            "error" => ActivityLevel::Error,
            _ => ActivityLevel::Info,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityEntry {
    pub id: String,
    pub timestamp_ist: String,
    pub timestamp_ms: i64,
    pub journey_id: Option<String>,
    pub job_id: Option<String>,
    pub level: ActivityLevel,
    pub action: String,
    #[serde(default)]
    pub state_transition: Option<String>,
    #[serde(default = "default_success")]
    pub success: bool,
    pub message: String,
}

fn default_success() -> bool {
    true
}
