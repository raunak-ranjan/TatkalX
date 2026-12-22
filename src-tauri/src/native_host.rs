use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::activity_log::{ActivityEntry, ActivityLevel};
use crate::copilot::validate_pnr_number;
use crate::schedule::ist_now;
use crate::storage::{BridgeStateUpdate, Storage};

pub const NATIVE_HOST_NAME: &str = "com.tatkalx.bridge";
pub const MAX_NATIVE_MESSAGE_BYTES: usize = 1024 * 1024;
pub const BRIDGE_COMMAND_TTL_MS: i64 = 5 * 60 * 1000;

const ALLOWED_EVENT_TYPES: &[&str] = &[
    "BrowserConnected",
    "IRCTCPageDetected",
    "LoginRequired",
    "Authenticated",
    "SessionExpired",
    "JourneyPageDetected",
    "JourneyFieldsPrepared",
    "PassengerFieldsPrepared",
    "FieldVerificationFailed",
    "NetworkFailure",
    "BookingReviewDetected",
    "BookingConfirmationDetected",
    "PNRDetected",
    "ExtensionDisconnected",
    "Heartbeat",
    "CommandAck",
    "CommandResult",
];

const ALLOWED_PAGE_STATES: &[&str] = &[
    "IRCTCPageDetected",
    "LoginPage",
    "AuthenticationRequired",
    "Authenticated",
    "JourneySearchPage",
    "PassengerDetailsPage",
    "BookingReviewPage",
    "PaymentPage",
    "BookingConfirmationPage",
    "SessionExpired",
    "UnknownPage",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BridgeCommandStatus {
    Queued,
    Delivered,
    Executing,
    Succeeded,
    PartiallySucceeded,
    Failed,
    Expired,
}

impl BridgeCommandStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Delivered => "delivered",
            Self::Executing => "executing",
            Self::Succeeded => "succeeded",
            Self::PartiallySucceeded => "partiallySucceeded",
            Self::Failed => "failed",
            Self::Expired => "expired",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "queued" => Self::Queued,
            "delivered" => Self::Delivered,
            "executing" => Self::Executing,
            "succeeded" => Self::Succeeded,
            "partiallySucceeded" => Self::PartiallySucceeded,
            "expired" => Self::Expired,
            _ => Self::Failed,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldVerificationResult {
    pub field: String,
    pub matched: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionBridgeMessage {
    pub request_id: String,
    pub timestamp_ist: String,
    pub event_type: String,
    pub page_state: String,
    pub command_id: Option<String>,
    pub command_status: Option<BridgeCommandStatus>,
    pub pnr_number: Option<String>,
    pub summary: Option<String>,
    pub field_results: Option<Vec<FieldVerificationResult>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JourneyPrepPayload {
    pub journey_id: String,
    pub from_station: String,
    pub to_station: String,
    pub journey_date: String,
    pub travel_class: String,
    pub quota: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PassengerPrepItem {
    pub name: String,
    pub age: u8,
    pub gender: String,
    pub berth: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PassengerPrepPayload {
    pub journey_id: String,
    pub passengers: Vec<PassengerPrepItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingBridgeCommand {
    pub command_id: String,
    pub command_type: String,
    pub journey_prep: Option<JourneyPrepPayload>,
    pub passenger_prep: Option<PassengerPrepPayload>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeHostResponse {
    pub ok: bool,
    pub request_id: String,
    pub error: Option<String>,
    pub pending_command: Option<PendingBridgeCommand>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeBridgeState {
    pub connected: bool,
    pub host_registered: bool,
    pub registered_extension_id: Option<String>,
    pub page_state: String,
    pub last_event_type: Option<String>,
    pub last_event_ist: Option<String>,
    pub last_successful_sync_ist: Option<String>,
    pub last_summary: Option<String>,
    pub detected_pnr: Option<String>,
    pub field_results: Vec<FieldVerificationResult>,
    pub pending_command_count: usize,
    pub last_command_id: Option<String>,
    pub last_command_type: Option<String>,
    pub last_command_status: Option<BridgeCommandStatus>,
    pub last_command_summary: Option<String>,
}

pub fn validate_extension_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.len() == 32 && trimmed.chars().all(|c| ('a'..='p').contains(&c)) {
        Ok(trimmed)
    } else {
        Err(
            "Chrome extension ID must be exactly 32 lowercase characters (a-p) from chrome://extensions."
                .to_string(),
        )
    }
}

pub fn validate_bridge_message(msg: &ExtensionBridgeMessage) -> Result<(), String> {
    if msg.request_id.trim().is_empty() || msg.request_id.len() > 128 {
        return Err("Invalid or missing requestId.".to_string());
    }
    if msg.timestamp_ist.trim().is_empty() || msg.timestamp_ist.len() > 64 {
        return Err("Invalid or missing timestampIst.".to_string());
    }
    if !ALLOWED_EVENT_TYPES.contains(&msg.event_type.as_str()) {
        return Err(format!(
            "Unsupported bridge eventType '{}'.",
            msg.event_type
        ));
    }
    if !ALLOWED_PAGE_STATES.contains(&msg.page_state.as_str()) {
        return Err(format!(
            "Unsupported bridge pageState '{}'.",
            msg.page_state
        ));
    }
    if let Some(ref pnr) = msg.pnr_number {
        validate_pnr_number(pnr)?;
    }
    Ok(())
}

pub fn read_native_message<R: Read>(reader: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_NATIVE_MESSAGE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Invalid native message length: {len} bytes."),
        ));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    Ok(Some(payload))
}

pub fn write_native_message<W: Write>(writer: &mut W, resp: &NativeHostResponse) -> io::Result<()> {
    let bytes = serde_json::to_vec(resp)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    if bytes.len() > MAX_NATIVE_MESSAGE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Native response exceeds 1 MiB limit.",
        ));
    }
    let len = u32::try_from(bytes.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Response too large."))?;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(&bytes)?;
    writer.flush()
}

pub fn handle_bridge_message(storage: &Storage, raw_json: &[u8]) -> NativeHostResponse {
    if raw_json.len() > MAX_NATIVE_MESSAGE_BYTES {
        return NativeHostResponse {
            ok: false,
            request_id: String::new(),
            error: Some("Message exceeds 1 MiB limit.".to_string()),
            pending_command: None,
        };
    }

    let msg: ExtensionBridgeMessage = match serde_json::from_slice(raw_json) {
        Ok(m) => m,
        Err(err) => {
            return NativeHostResponse {
                ok: false,
                request_id: String::new(),
                error: Some(format!("Malformed bridge JSON: {err}")),
                pending_command: None,
            };
        }
    };

    if let Err(err) = validate_bridge_message(&msg) {
        return NativeHostResponse {
            ok: false,
            request_id: msg.request_id,
            error: Some(err),
            pending_command: None,
        };
    }

    let connected = msg.event_type != "ExtensionDisconnected";
    let safe_summary = msg.summary.as_deref().map(|s| {
        s.chars()
            .filter(|c| !c.is_control())
            .take(240)
            .collect::<String>()
    });

    let now = ist_now();
    let now_ist_str = now.to_rfc3339();
    let now_ms = now.timestamp_millis();
    let _ = storage.expire_stale_bridge_commands(now_ms);

    let field_results = msg.field_results.as_deref().unwrap_or(&[]);
    let derived_command_status = msg.command_id.as_deref().map(|_| {
        derive_verified_command_status(msg.command_status, &msg.event_type, field_results)
    });

    if let (Some(cmd_id), Some(status)) = (msg.command_id.as_deref(), derived_command_status) {
        let _ = storage.update_bridge_command_status(
            cmd_id,
            status,
            safe_summary.as_deref(),
            field_results,
            &now_ist_str,
        );
    }

    if let Err(err) = storage.update_bridge_state(&BridgeStateUpdate {
        connected,
        page_state: &msg.page_state,
        event_type: &msg.event_type,
        timestamp_ist: &msg.timestamp_ist,
        successful_sync_ist: if connected { Some(&now_ist_str) } else { None },
        summary: safe_summary.as_deref(),
        detected_pnr: msg.pnr_number.as_deref(),
        field_results,
        command_id: msg.command_id.as_deref(),
        command_status: derived_command_status,
    }) {
        return NativeHostResponse {
            ok: false,
            request_id: msg.request_id,
            error: Some(format!("Failed to persist bridge state: {err}")),
            pending_command: None,
        };
    }

    let _ = storage.insert_activity(&ActivityEntry {
        id: uuid::Uuid::new_v4().to_string(),
        timestamp_ist: now.to_rfc3339(),
        timestamp_ms: now_ms,
        journey_id: None,
        job_id: None,
        level: if msg.event_type == "FieldVerificationFailed"
            || msg.event_type == "NetworkFailure"
            || matches!(
                derived_command_status,
                Some(BridgeCommandStatus::Failed | BridgeCommandStatus::PartiallySucceeded)
            ) {
            ActivityLevel::Warning
        } else {
            ActivityLevel::Info
        },
        action: format!("bridge_{}", msg.event_type),
        state_transition: Some(msg.page_state.clone()),
        success: !matches!(derived_command_status, Some(BridgeCommandStatus::Failed)),
        message: safe_summary.unwrap_or_else(|| {
            format!(
                "Chrome bridge event '{}' on state '{}'.",
                msg.event_type, msg.page_state
            )
        }),
    });

    let pending_command = storage.claim_next_bridge_command(now_ms).ok().flatten();

    NativeHostResponse {
        ok: true,
        request_id: msg.request_id,
        error: None,
        pending_command,
    }
}

/// Never allows a preparation command to be reported `Succeeded` unless
/// explicit DOM verification (`field_results`) is non-empty and all matched.
pub fn derive_verified_command_status(
    reported: Option<BridgeCommandStatus>,
    event_type: &str,
    field_results: &[FieldVerificationResult],
) -> BridgeCommandStatus {
    if let Some(BridgeCommandStatus::Executing) = reported {
        return BridgeCommandStatus::Executing;
    }
    if event_type == "CommandAck" {
        return BridgeCommandStatus::Executing;
    }
    if !field_results.is_empty() {
        let matched_count = field_results.iter().filter(|f| f.matched).count();
        if matched_count == field_results.len() {
            return BridgeCommandStatus::Succeeded;
        }
        if matched_count > 0 {
            return BridgeCommandStatus::PartiallySucceeded;
        }
        return BridgeCommandStatus::Failed;
    }
    match reported {
        Some(BridgeCommandStatus::Succeeded) => BridgeCommandStatus::Failed,
        Some(other) => other,
        None => BridgeCommandStatus::Failed,
    }
}

pub fn run_stdio_loop(db_path: &Path) -> Result<(), String> {
    let storage = Storage::open(db_path).map_err(|e| e.to_string())?;
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut writer = stdout.lock();

    while let Some(raw) = read_native_message(&mut reader).map_err(|e| e.to_string())? {
        let resp = handle_bridge_message(&storage, &raw);
        write_native_message(&mut writer, &resp).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn build_native_host_manifest_json(
    exe_path: &Path,
    extension_id: &str,
) -> Result<String, String> {
    let valid_id = validate_extension_id(extension_id)?;
    let manifest = serde_json::json!({
        "name": NATIVE_HOST_NAME,
        "description": "TatkalX Chrome Companion Native Messaging Host",
        "path": exe_path.to_string_lossy(),
        "type": "stdio",
        "allowed_origins": [format!("chrome-extension://{valid_id}/")]
    });
    serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())
}

pub fn native_host_manifest_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(format!("{NATIVE_HOST_NAME}.json"))
}

#[cfg(windows)]
pub fn register_windows_native_host(
    app_data_dir: &Path,
    exe_path: &Path,
    extension_id: &str,
) -> Result<PathBuf, String> {
    use std::ptr::null_mut;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE,
        REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    let json = build_native_host_manifest_json(exe_path, extension_id)?;
    std::fs::create_dir_all(app_data_dir).map_err(|e| e.to_string())?;
    let manifest_path = native_host_manifest_path(app_data_dir);
    std::fs::write(&manifest_path, json).map_err(|e| e.to_string())?;

    let subkey = format!("Software\\Google\\Chrome\\NativeMessagingHosts\\{NATIVE_HOST_NAME}\0");
    let subkey_w: Vec<u16> = subkey.encode_utf16().collect();
    let mut hkey: HKEY = null_mut();
    let create_status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey_w.as_ptr(),
            0,
            null_mut(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            null_mut(),
            &mut hkey,
            null_mut(),
        )
    };
    if create_status != 0 {
        return Err(format!(
            "Failed to open Chrome NativeMessagingHosts registry key (code {create_status})."
        ));
    }

    let val_w: Vec<u16> = format!("{}\0", manifest_path.to_string_lossy())
        .encode_utf16()
        .collect();
    let empty_name: [u16; 1] = [0];
    let set_status = unsafe {
        RegSetValueExW(
            hkey,
            empty_name.as_ptr(),
            0,
            REG_SZ,
            val_w.as_ptr() as *const u8,
            (val_w.len() * 2) as u32,
        )
    };
    unsafe {
        RegCloseKey(hkey);
    }
    if set_status != 0 {
        return Err(format!(
            "Failed to write NativeMessagingHosts registry path (code {set_status})."
        ));
    }

    Ok(manifest_path)
}

#[cfg(not(windows))]
pub fn register_windows_native_host(
    app_data_dir: &Path,
    exe_path: &Path,
    extension_id: &str,
) -> Result<PathBuf, String> {
    let json = build_native_host_manifest_json(exe_path, extension_id)?;
    std::fs::create_dir_all(app_data_dir).map_err(|e| e.to_string())?;
    let manifest_path = native_host_manifest_path(app_data_dir);
    std::fs::write(&manifest_path, json).map_err(|e| e.to_string())?;
    Ok(manifest_path)
}

#[cfg(windows)]
pub fn unregister_windows_native_host(app_data_dir: &Path) -> Result<(), String> {
    use windows_sys::Win32::System::Registry::{RegDeleteKeyW, HKEY_CURRENT_USER};

    let subkey_w: Vec<u16> =
        format!("Software\\Google\\Chrome\\NativeMessagingHosts\\{NATIVE_HOST_NAME}\0")
            .encode_utf16()
            .collect();
    let _ = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, subkey_w.as_ptr()) };
    let manifest_path = native_host_manifest_path(app_data_dir);
    if manifest_path.exists() {
        std::fs::remove_file(manifest_path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn unregister_windows_native_host(app_data_dir: &Path) -> Result<(), String> {
    let manifest_path = native_host_manifest_path(app_data_dir);
    if manifest_path.exists() {
        std::fs::remove_file(manifest_path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn validates_extension_id_and_manifest_generation() {
        assert!(validate_extension_id("invalid").is_err());
        assert!(validate_extension_id("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz").is_err());
        let id = "abcdefghijklmnopabcdefghijklmnop";
        assert_eq!(validate_extension_id(id).unwrap(), id);

        let manifest =
            build_native_host_manifest_json(Path::new(r"C:\Apps\tatkalx.exe"), id).unwrap();
        assert!(manifest.contains("com.tatkalx.bridge"));
        assert!(manifest.contains("chrome-extension://abcdefghijklmnopabcdefghijklmnop/"));
    }

    #[test]
    fn native_messaging_framing_roundtrips_and_rejects_oversized_or_unknown_messages() {
        let storage = Storage::open_in_memory().expect("db");

        // Valid framed message
        let msg = ExtensionBridgeMessage {
            request_id: "req-1".into(),
            timestamp_ist: "2026-12-21T12:00:00+05:30".into(),
            event_type: "JourneyPageDetected".into(),
            page_state: "JourneySearchPage".into(),
            command_id: None,
            command_status: None,
            pnr_number: None,
            summary: Some("Visible search form ready".into()),
            field_results: None,
        };
        let payload = serde_json::to_vec(&msg).unwrap();
        let mut framed = Vec::new();
        framed.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        framed.extend_from_slice(&payload);

        let mut cursor = Cursor::new(framed);
        let read_back = read_native_message(&mut cursor).unwrap().unwrap();
        let resp = handle_bridge_message(&storage, &read_back);
        assert!(resp.ok);
        assert_eq!(resp.request_id, "req-1");

        // Oversized message rejected
        let mut bad_frame = Vec::new();
        bad_frame.extend_from_slice(&((MAX_NATIVE_MESSAGE_BYTES as u32) + 1).to_le_bytes());
        let mut bad_cursor = Cursor::new(bad_frame);
        assert!(read_native_message(&mut bad_cursor).is_err());

        // Unknown message type rejected
        let unknown = br#"{"requestId":"r2","timestampIst":"2026-12-21T12:00:00+05:30","eventType":"ArbitraryExec","pageState":"UnknownPage"}"#;
        let err_resp = handle_bridge_message(&storage, unknown);
        assert!(!err_resp.ok);
        assert!(err_resp.error.unwrap().contains("Unsupported"));
    }

    #[test]
    fn command_lifecycle_transitions_prevent_duplicates_and_false_success() {
        let storage = Storage::open_in_memory().expect("db");
        let cmd = PendingBridgeCommand {
            command_id: "cmd-1".into(),
            command_type: "PrepareJourney".into(),
            journey_prep: Some(JourneyPrepPayload {
                journey_id: "j-life-1".into(),
                from_station: "HWH".into(),
                to_station: "NDLS".into(),
                journey_date: "2026-12-25".into(),
                travel_class: "3A".into(),
                quota: Some("TATKAL".into()),
            }),
            passenger_prep: None,
        };
        storage.enqueue_bridge_command(&cmd).expect("enqueue");

        // Duplicate active command for same journey + type must be rejected
        let dup = PendingBridgeCommand {
            command_id: "cmd-2".into(),
            ..cmd.clone()
        };
        assert!(storage.enqueue_bridge_command(&dup).is_err());

        // Heartbeat claims queued command -> Delivered
        let hb = br#"{"requestId":"hb1","timestampIst":"2026-12-22T10:00:00+05:30","eventType":"Heartbeat","pageState":"JourneySearchPage"}"#;
        let hb_resp = handle_bridge_message(&storage, hb);
        assert_eq!(hb_resp.pending_command.unwrap().command_id, "cmd-1");
        assert_eq!(
            storage.get_bridge_state().unwrap().last_command_status,
            Some(BridgeCommandStatus::Delivered)
        );

        // CommandAck -> Executing
        let ack = br#"{"requestId":"ack1","timestampIst":"2026-12-22T10:00:01+05:30","eventType":"CommandAck","pageState":"JourneySearchPage","commandId":"cmd-1","commandStatus":"executing","summary":"Executing"}"#;
        assert!(handle_bridge_message(&storage, ack).ok);
        assert_eq!(
            storage.get_bridge_state().unwrap().last_command_status,
            Some(BridgeCommandStatus::Executing)
        );

        // Partial verification (1 matched, 1 failed) -> PartiallySucceeded (never Succeeded!)
        let partial = br#"{"requestId":"res1","timestampIst":"2026-12-22T10:00:02+05:30","eventType":"CommandResult","pageState":"JourneySearchPage","commandId":"cmd-1","commandStatus":"succeeded","summary":"Partial","fieldResults":[{"field":"fromStation","matched":true},{"field":"quota","matched":false,"reason":"Unavailable"}]}"#;
        assert!(handle_bridge_message(&storage, partial).ok);
        assert_eq!(
            storage.get_bridge_state().unwrap().last_command_status,
            Some(BridgeCommandStatus::PartiallySucceeded)
        );

        // Stale command expiration
        let expired_cmd = PendingBridgeCommand {
            command_id: "cmd-exp".into(),
            command_type: "PreparePassengers".into(),
            journey_prep: None,
            passenger_prep: Some(PassengerPrepPayload {
                journey_id: "j-life-1".into(),
                passengers: vec![],
            }),
        };
        storage
            .enqueue_bridge_command(&expired_cmd)
            .expect("enqueue");
        let expired_count = storage
            .expire_stale_bridge_commands(ist_now().timestamp_millis() + BRIDGE_COMMAND_TTL_MS + 10)
            .expect("expire");
        assert_eq!(expired_count, 1);
        assert_eq!(
            storage.get_bridge_state().unwrap().last_command_status,
            Some(BridgeCommandStatus::Expired)
        );
    }

    #[test]
    fn diagnostics_isolate_journey_and_passenger_commands_by_command_id() {
        let storage = Storage::open_in_memory().expect("db");

        // 1. Run a PreparePassengers command that partially fails
        let pax_cmd = PendingBridgeCommand {
            command_id: "cmd-pax-1".into(),
            command_type: "PreparePassengers".into(),
            journey_prep: None,
            passenger_prep: Some(PassengerPrepPayload {
                journey_id: "j-iso-1".into(),
                passengers: vec![PassengerPrepItem {
                    name: "Aarav".into(),
                    age: 28,
                    gender: "Male".into(),
                    berth: "Lower".into(),
                }],
            }),
        };
        storage
            .enqueue_bridge_command(&pax_cmd)
            .expect("enqueue pax");
        let hb1 = br#"{"requestId":"h1","timestampIst":"2026-12-22T10:15:00+05:30","eventType":"Heartbeat","pageState":"PassengerDetailsPage"}"#;
        assert_eq!(
            handle_bridge_message(&storage, hb1)
                .pending_command
                .unwrap()
                .command_id,
            "cmd-pax-1"
        );
        let pax_res = br#"{"requestId":"p1","timestampIst":"2026-12-22T10:15:01+05:30","eventType":"CommandResult","pageState":"PassengerDetailsPage","commandId":"cmd-pax-1","commandStatus":"partiallySucceeded","summary":"Passenger check","fieldResults":[{"field":"passenger[0].name","matched":false,"reason":"Name input not found."},{"field":"passenger[0].age","matched":true}]}"#;
        assert!(handle_bridge_message(&storage, pax_res).ok);
        assert_eq!(storage.get_bridge_state().unwrap().field_results.len(), 2);

        // 2. Queue a new PrepareJourney command: stale passenger diagnostics MUST NOT appear
        let j_cmd = PendingBridgeCommand {
            command_id: "cmd-jrn-2".into(),
            command_type: "PrepareJourney".into(),
            journey_prep: Some(JourneyPrepPayload {
                journey_id: "j-iso-1".into(),
                from_station: "HWH".into(),
                to_station: "NDLS".into(),
                journey_date: "2026-12-25".into(),
                travel_class: "3A".into(),
                quota: Some("TATKAL".into()),
            }),
            passenger_prep: None,
        };
        storage
            .enqueue_bridge_command(&j_cmd)
            .expect("enqueue journey");

        let queued_state = storage.get_bridge_state().unwrap();
        assert_eq!(queued_state.last_command_id.as_deref(), Some("cmd-jrn-2"));
        assert_eq!(
            queued_state.last_command_type.as_deref(),
            Some("PrepareJourney")
        );
        assert_eq!(
            queued_state.last_command_status,
            Some(BridgeCommandStatus::Queued)
        );
        assert!(
            queued_state.field_results.is_empty(),
            "New PrepareJourney command must not show stale passenger field results"
        );

        // 3. Delayed result for cmd-pax-1 or mismatched passenger field under cmd-jrn-2 cannot pollute PrepareJourney
        let mismatch = br#"{"requestId":"m1","timestampIst":"2026-12-22T10:15:03+05:30","eventType":"CommandResult","pageState":"JourneySearchPage","commandId":"cmd-jrn-2","commandStatus":"succeeded","summary":"Journey prepared","fieldResults":[{"field":"fromStation","matched":true},{"field":"passenger[0].name","matched":false}]}"#;
        assert!(handle_bridge_message(&storage, mismatch).ok);
        let final_state = storage.get_bridge_state().unwrap();
        assert_eq!(final_state.last_command_id.as_deref(), Some("cmd-jrn-2"));
        assert_eq!(final_state.field_results.len(), 1);
        assert_eq!(final_state.field_results[0].field, "fromStation");
    }
}
