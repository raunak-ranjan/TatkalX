use serde::{Deserialize, Serialize};

use crate::journey::{validate_journey, Gender, Journey};
use crate::schedule::ist_now;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CopilotLoginState {
    BrowserNotAvailable,
    BrowserLaunching,
    LoginPageDetected,
    CredentialsAvailableInChrome,
    AuthenticationRequired,
    WaitingForCaptcha,
    WaitingForOtp,
    AuthenticationInProgress,
    Authenticated,
    SessionExpired,
    UnknownPage,
    ConnectionError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CopilotStepStatus {
    Ready,
    InProgress,
    WaitingForYou,
    AttentionRequired,
    Completed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CopilotFieldCheck {
    pub field_key: String,
    pub label: String,
    pub value_preview: String,
    pub filled: bool,
    pub fill_mode: String,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CopilotPassengerPrep {
    pub index: usize,
    pub name: String,
    pub age: u8,
    pub gender: Gender,
    pub berth: String,
    pub valid: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CopilotPreparationPlan {
    pub journey_id: String,
    pub ready_for_assisted_prep: bool,
    pub step_status: CopilotStepStatus,
    pub blockers: Vec<String>,
    pub journey_fields: Vec<CopilotFieldCheck>,
    pub passengers: Vec<CopilotPassengerPrep>,
    pub manual_only_fields: Vec<String>,
    pub final_review_checklist: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RecoverableFailureKind {
    NetworkInterruption,
    PageLoadTimeout,
    DnsFailure,
    TemporaryConnectionFailure,
    NavigationTimeout,
    TemporaryServerError,
    UncertainSubmissionResponse,
    AuthenticationRequired,
    CaptchaOrOtpRequired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkRetryPolicy {
    pub initial_delay_ms: u64,
    pub max_delay_ms: u64,
    pub max_jitter_ms: u64,
    pub max_consecutive_retries: u32,
}

impl Default for NetworkRetryPolicy {
    fn default() -> Self {
        Self {
            initial_delay_ms: 2_500,
            max_delay_ms: 30_000,
            max_jitter_ms: 500,
            max_consecutive_retries: 4,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkRetryState {
    pub attempt: u32,
    pub max_retries: u32,
    pub next_delay_ms: Option<u64>,
    pub next_retry_at_ms: Option<i64>,
    pub cancelled: bool,
    pub retry_allowed: bool,
    pub status: CopilotStepStatus,
    pub message: String,
}

impl Default for NetworkRetryState {
    fn default() -> Self {
        Self {
            attempt: 0,
            max_retries: NetworkRetryPolicy::default().max_consecutive_retries,
            next_retry_at_ms: None,
            next_delay_ms: None,
            cancelled: false,
            retry_allowed: true,
            status: CopilotStepStatus::Ready,
            message: "No network recovery retries active.".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PnrRecord {
    pub id: String,
    pub journey_id: String,
    pub pnr_number: String,
    pub train_number: String,
    pub journey_date: String,
    pub confirmed_by_user: bool,
    pub status_note: String,
    pub created_at_ist: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PnrDetectionResult {
    pub detected_pnr: Option<String>,
    pub confirmed_evidence_found: bool,
    pub requires_user_confirmation: bool,
    pub message: String,
    pub live_tracking_available: bool,
}

pub fn transition_login_state(
    current: CopilotLoginState,
    event: &str,
) -> (CopilotLoginState, CopilotStepStatus, String) {
    match event {
        "chrome_missing" => (
            CopilotLoginState::BrowserNotAvailable,
            CopilotStepStatus::AttentionRequired,
            "Google Chrome was not detected. Install Chrome or use the default browser fallback.".to_string(),
        ),
        "launch_chrome" => (
            CopilotLoginState::BrowserLaunching,
            CopilotStepStatus::InProgress,
            "Opening official IRCTC train-search page in your existing Chrome profile.".to_string(),
        ),
        "login_required" => (
            CopilotLoginState::LoginPageDetected,
            CopilotStepStatus::WaitingForYou,
            "Login required in Chrome. Select your saved IRCTC credential via Chrome Password Manager.".to_string(),
        ),
        "chrome_autofill_hint" => (
            CopilotLoginState::CredentialsAvailableInChrome,
            CopilotStepStatus::WaitingForYou,
            "If Chrome Password Manager did not autofill, click the username field in Chrome or open chrome://password-manager/passwords to save/select your IRCTC login. TatkalX never stores or reads passwords.".to_string(),
        ),
        "captcha_required" => (
            CopilotLoginState::WaitingForCaptcha,
            CopilotStepStatus::WaitingForYou,
            "Solve the visible IRCTC CAPTCHA in Chrome and proceed.".to_string(),
        ),
        "otp_required" => (
            CopilotLoginState::WaitingForOtp,
            CopilotStepStatus::WaitingForYou,
            "Enter the OTP in Chrome to complete authentication.".to_string(),
        ),
        "auth_in_progress" => (
            CopilotLoginState::AuthenticationInProgress,
            CopilotStepStatus::InProgress,
            "Authentication in progress inside Chrome.".to_string(),
        ),
        "authenticated" => (
            CopilotLoginState::Authenticated,
            CopilotStepStatus::Completed,
            "User confirmed authenticated IRCTC session in Chrome. Ready for form assistance review.".to_string(),
        ),
        "session_expired" => (
            CopilotLoginState::SessionExpired,
            CopilotStepStatus::AttentionRequired,
            "IRCTC session expired. Re-authenticate in Chrome using Chrome Password Manager, CAPTCHA, and OTP.".to_string(),
        ),
        "connection_error" => (
            CopilotLoginState::ConnectionError,
            CopilotStepStatus::Failed,
            "Connection issue reported while accessing IRCTC. Use bounded retry recovery or check network connectivity.".to_string(),
        ),
        _ => (
            current,
            CopilotStepStatus::AttentionRequired,
            "Unable to verify page state automatically. Confirm the current IRCTC page state manually.".to_string(),
        ),
    }
}

pub fn build_copilot_preparation_plan(journey: &Journey) -> CopilotPreparationPlan {
    let mut blockers = Vec::new();
    if let Err(err) = validate_journey(journey) {
        blockers.push(err.to_string());
    }
    if !journey.origin_date_confirmed {
        blockers.push("Originating-station departure date is not confirmed.".to_string());
    }
    if !journey.route_confirmed {
        blockers.push("Train route and boarding order are not confirmed.".to_string());
    }

    let effective_boarding = journey
        .boarding_station
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| journey.from.trim());

    let journey_fields = vec![
        CopilotFieldCheck {
            field_key: "trainNumber".into(),
            label: "Train Number".into(),
            value_preview: journey.train_number.trim().to_string(),
            filled: journey.train_number.trim().len() == 5,
            fill_mode: "copy_assist".into(),
            note: "Search this 5-digit train on IRCTC train-search.".into(),
        },
        CopilotFieldCheck {
            field_key: "fromTo".into(),
            label: "From / Boarding → To".into(),
            value_preview: format!("{effective_boarding} → {}", journey.to.trim()),
            filled: !effective_boarding.is_empty() && !journey.to.trim().is_empty(),
            fill_mode: "copy_assist".into(),
            note: "Verify boarding station vs originating station on IRCTC.".into(),
        },
        CopilotFieldCheck {
            field_key: "journeyDate".into(),
            label: "Journey / Boarding Date".into(),
            value_preview: journey
                .boarding_date
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&journey.journey_date)
                .to_string(),
            filled: !journey.journey_date.trim().is_empty(),
            fill_mode: "copy_assist".into(),
            note: "Tatkal opening uses originating-station departure date.".into(),
        },
        CopilotFieldCheck {
            field_key: "travelClass".into(),
            label: "Tatkal Class".into(),
            value_preview: serde_json::to_string(&journey.travel_class)
                .unwrap_or_else(|_| "3A".into())
                .trim_matches('"')
                .to_string(),
            filled: true,
            fill_mode: "copy_assist".into(),
            note: "Select Tatkal (TQ) quota and verify seat availability on IRCTC.".into(),
        },
    ];

    let passengers: Vec<CopilotPassengerPrep> = journey
        .passengers
        .iter()
        .enumerate()
        .map(|(idx, p)| CopilotPassengerPrep {
            index: idx + 1,
            name: p.name.clone(),
            age: p.age,
            gender: p.gender,
            berth: p.berth.clone(),
            valid: !p.name.trim().is_empty() && (1..=120).contains(&p.age),
        })
        .collect();

    let ready = blockers.is_empty()
        && !passengers.is_empty()
        && passengers.len() <= 4
        && passengers.iter().all(|p| p.valid);

    CopilotPreparationPlan {
        journey_id: journey.id.clone(),
        ready_for_assisted_prep: ready,
        step_status: if ready {
            CopilotStepStatus::Ready
        } else {
            CopilotStepStatus::AttentionRequired
        },
        blockers,
        journey_fields,
        passengers,
        manual_only_fields: vec![
            "IRCTC Username & Password (handled natively by Google Chrome Password Manager)".into(),
            "IRCTC Login & Booking CAPTCHA (user-solved)".into(),
            "Mobile / Aadhaar / Bank OTP (user-entered)".into(),
            "Quota (TQ), live fare, and seat availability confirmation".into(),
            "Final booking submission & UPI/payment approval (strictly user-controlled)".into(),
        ],
        final_review_checklist: vec![
            "Verify train number, originating date, boarding station, and destination on IRCTC."
                .into(),
            "Confirm Tatkal (TQ) quota and passenger names/ages/berth preferences match ID proof."
                .into(),
            "Review total fare and seat availability before clicking Book / Pay.".into(),
            "Complete UPI / payment approval personally; TatkalX stops before protected checkout."
                .into(),
        ],
    }
}

pub fn plan_network_retry(
    policy: &NetworkRetryPolicy,
    state: &mut NetworkRetryState,
    failure: RecoverableFailureKind,
    now_ms: i64,
    jitter_seed: u64,
) -> NetworkRetryState {
    if state.cancelled {
        state.retry_allowed = false;
        state.next_delay_ms = None;
        state.next_retry_at_ms = None;
        state.status = CopilotStepStatus::AttentionRequired;
        state.message = "Network retries cancelled by user.".to_string();
        return state.clone();
    }

    match failure {
        RecoverableFailureKind::UncertainSubmissionResponse => {
            state.retry_allowed = false;
            state.next_delay_ms = None;
            state.next_retry_at_ms = None;
            state.status = CopilotStepStatus::AttentionRequired;
            state.message = "Uncertain submission response: automatic retry blocked to prevent duplicate booking submissions. Check IRCTC Booked Ticket History manually.".to_string();
            return state.clone();
        }
        RecoverableFailureKind::AuthenticationRequired
        | RecoverableFailureKind::CaptchaOrOtpRequired => {
            state.retry_allowed = false;
            state.next_delay_ms = None;
            state.next_retry_at_ms = None;
            state.status = CopilotStepStatus::WaitingForYou;
            state.message = "Automatic retry paused: user authentication, CAPTCHA, or OTP is required in Chrome.".to_string();
            return state.clone();
        }
        _ => {}
    }

    if state.attempt >= policy.max_consecutive_retries {
        state.retry_allowed = false;
        state.next_delay_ms = None;
        state.next_retry_at_ms = None;
        state.status = CopilotStepStatus::Failed;
        state.message = format!(
            "Maximum consecutive retries ({}) reached. Verify your internet connection and retry manually.",
            policy.max_consecutive_retries
        );
        return state.clone();
    }

    let exp = policy
        .initial_delay_ms
        .saturating_mul(1u64 << state.attempt.min(8))
        .min(policy.max_delay_ms);
    let jitter = if policy.max_jitter_ms > 0 {
        jitter_seed % (policy.max_jitter_ms + 1)
    } else {
        0
    };
    let delay_ms = exp.saturating_add(jitter);
    state.attempt += 1;
    state.retry_allowed = true;
    state.next_delay_ms = Some(delay_ms);
    state.next_retry_at_ms = Some(now_ms.saturating_add(delay_ms as i64));
    state.status = CopilotStepStatus::InProgress;
    state.message = format!(
        "Recoverable network issue detected. Retry {}/{} scheduled in {:.1}s.",
        state.attempt,
        policy.max_consecutive_retries,
        (delay_ms as f64) / 1000.0
    );
    state.clone()
}

pub fn cancel_network_retry(state: &mut NetworkRetryState) -> NetworkRetryState {
    state.cancelled = true;
    state.retry_allowed = false;
    state.next_delay_ms = None;
    state.next_retry_at_ms = None;
    state.status = CopilotStepStatus::AttentionRequired;
    state.message = "Retries cancelled immediately by user.".to_string();
    state.clone()
}

pub fn validate_pnr_number(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.len() == 10 && trimmed.chars().all(|c| c.is_ascii_digit()) {
        Ok(trimmed.to_string())
    } else {
        Err("PNR number must be exactly 10 digits.".to_string())
    }
}

/// Detects a PNR only when BOTH visible booking-confirmation evidence
/// (such as "PNR" + "booked"/"confirmed"/"transaction") and a 10-digit token
/// appear in user-pasted or visible confirmation text.
pub fn detect_visible_pnr_from_confirmation_text(text: &str) -> PnrDetectionResult {
    let lower = text.to_ascii_lowercase();
    let has_confirmation_evidence = (lower.contains("confirmed")
        || lower.contains("booked")
        || lower.contains("booking success")
        || lower.contains("ticket booked")
        || lower.contains("transaction id"))
        && lower.contains("pnr");

    let candidate = text
        .split(|c: char| !c.is_ascii_digit())
        .find(|tok| tok.len() == 10);

    if has_confirmation_evidence {
        if let Some(pnr) = candidate {
            return PnrDetectionResult {
                detected_pnr: Some(pnr.to_string()),
                confirmed_evidence_found: true,
                requires_user_confirmation: true,
                message: format!(
                    "Detected 10-digit PNR {pnr} with visible booking confirmation evidence. Confirm before saving locally."
                ),
                live_tracking_available: false,
            };
        }
    }

    PnrDetectionResult {
        detected_pnr: None,
        confirmed_evidence_found: false,
        requires_user_confirmation: true,
        message: "No confirmed booking evidence with a 10-digit PNR was detected. TatkalX never infers booking success from navigation alone.".to_string(),
        live_tracking_available: false,
    }
}

pub fn build_pnr_record(
    journey_id: &str,
    pnr_number: &str,
    train_number: &str,
    journey_date: &str,
    status_note: &str,
) -> Result<PnrRecord, String> {
    let pnr = validate_pnr_number(pnr_number)?;
    Ok(PnrRecord {
        id: uuid::Uuid::new_v4().to_string(),
        journey_id: journey_id.trim().to_string(),
        pnr_number: pnr,
        train_number: train_number.trim().to_string(),
        journey_date: journey_date.trim().to_string(),
        confirmed_by_user: true,
        status_note: if status_note.trim().is_empty() {
            "Saved locally by user (manual PNR tracking only; no authorized live PNR API)."
                .to_string()
        } else {
            status_note.trim().to_string()
        },
        created_at_ist: ist_now().to_rfc3339(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journey::{Passenger, TravelClass};

    fn sample_journey() -> Journey {
        Journey {
            id: "j-copilot-1".to_string(),
            label: "Copilot Test".to_string(),
            train_number: "12301".to_string(),
            train_name: "Howrah Rajdhani".to_string(),
            from: "HWH".to_string(),
            to: "NDLS".to_string(),
            journey_date: "2027-04-10".to_string(),
            origin_departure_date: Some("2027-04-10".to_string()),
            origin_departure_time: Some("16:50".to_string()),
            boarding_station: None,
            boarding_date: None,
            origin_date_confirmed: true,
            route_confirmed: true,
            travel_class: TravelClass::ThirdAc,
            passengers: vec![Passenger {
                id: "p1".to_string(),
                name: "Aarav Verma".to_string(),
                age: 28,
                gender: Gender::Male,
                berth: "Lower".to_string(),
            }],
            automatic_mode: true,
            lead_time_minutes: 10,
            created_at: 1700000000000,
        }
    }

    #[test]
    fn login_state_transitions_cover_autofill_captcha_otp_and_session_expiry() {
        let (s1, st1, msg1) =
            transition_login_state(CopilotLoginState::BrowserLaunching, "chrome_autofill_hint");
        assert_eq!(s1, CopilotLoginState::CredentialsAvailableInChrome);
        assert_eq!(st1, CopilotStepStatus::WaitingForYou);
        assert!(msg1.contains("Chrome Password Manager"));
        assert!(msg1.contains("never stores or reads passwords"));

        let (s2, st2, _) = transition_login_state(s1, "captcha_required");
        assert_eq!(s2, CopilotLoginState::WaitingForCaptcha);
        assert_eq!(st2, CopilotStepStatus::WaitingForYou);

        let (s3, st3, _) = transition_login_state(s2, "otp_required");
        assert_eq!(s3, CopilotLoginState::WaitingForOtp);
        assert_eq!(st3, CopilotStepStatus::WaitingForYou);

        let (s4, st4, _) = transition_login_state(s3, "authenticated");
        assert_eq!(s4, CopilotLoginState::Authenticated);
        assert_eq!(st4, CopilotStepStatus::Completed);

        let (s5, st5, _) = transition_login_state(s4, "session_expired");
        assert_eq!(s5, CopilotLoginState::SessionExpired);
        assert_eq!(st5, CopilotStepStatus::AttentionRequired);
    }

    #[test]
    fn copilot_prep_validates_fields_max_passengers_and_missing_confirmations() {
        let mut j = sample_journey();
        let plan = build_copilot_preparation_plan(&j);
        assert!(plan.ready_for_assisted_prep);
        assert_eq!(plan.passengers.len(), 1);
        assert!(plan
            .manual_only_fields
            .iter()
            .any(|f| f.contains("Password Manager")));

        j.origin_date_confirmed = false;
        let unconfirmed = build_copilot_preparation_plan(&j);
        assert!(!unconfirmed.ready_for_assisted_prep);
        assert!(!unconfirmed.blockers.is_empty());

        // Enforce 4-passenger Tatkal limit
        j.origin_date_confirmed = true;
        while j.passengers.len() < 5 {
            j.passengers.push(j.passengers[0].clone());
        }
        let too_many = build_copilot_preparation_plan(&j);
        assert!(!too_many.ready_for_assisted_prep);
    }

    #[test]
    fn network_retry_backoff_cancellation_and_uncertain_submission_guard() {
        let policy = NetworkRetryPolicy::default();
        let mut state = NetworkRetryState::default();

        let r1 = plan_network_retry(
            &policy,
            &mut state,
            RecoverableFailureKind::PageLoadTimeout,
            1_000,
            200,
        );
        assert!(r1.retry_allowed);
        assert_eq!(r1.attempt, 1);
        assert_eq!(r1.next_delay_ms, Some(2_700));

        let r2 = plan_network_retry(
            &policy,
            &mut state,
            RecoverableFailureKind::NetworkInterruption,
            5_000,
            100,
        );
        assert_eq!(r2.attempt, 2);
        assert_eq!(r2.next_delay_ms, Some(5_100));

        // Uncertain submission response must NEVER auto-retry
        let mut uncertain_state = NetworkRetryState::default();
        let blocked = plan_network_retry(
            &policy,
            &mut uncertain_state,
            RecoverableFailureKind::UncertainSubmissionResponse,
            10_000,
            0,
        );
        assert!(!blocked.retry_allowed);
        assert_eq!(blocked.attempt, 0);
        assert!(blocked.message.contains("duplicate booking submissions"));

        // Immediate cancellation stops further retries
        let cancelled = cancel_network_retry(&mut state);
        assert!(cancelled.cancelled);
        assert!(!cancelled.retry_allowed);
        let after_cancel = plan_network_retry(
            &policy,
            &mut state,
            RecoverableFailureKind::TemporaryConnectionFailure,
            12_000,
            0,
        );
        assert!(!after_cancel.retry_allowed);
    }

    #[test]
    fn pnr_detection_requires_confirmation_evidence_and_validates_digits() {
        // Raw 10-digit number without confirmation context must NOT be treated as booked
        let no_ctx = detect_visible_pnr_from_confirmation_text("Sample number 4123456789");
        assert!(!no_ctx.confirmed_evidence_found);
        assert!(no_ctx.detected_pnr.is_none());

        // With explicit confirmation text + 10-digit PNR
        let confirmed = detect_visible_pnr_from_confirmation_text(
            "Ticket Booked Successfully! PNR: 4123456789 Transaction ID: 100001",
        );
        assert!(confirmed.confirmed_evidence_found);
        assert_eq!(confirmed.detected_pnr.as_deref(), Some("4123456789"));
        assert!(confirmed.requires_user_confirmation);
        assert!(!confirmed.live_tracking_available);

        assert!(validate_pnr_number("4123456789").is_ok());
        assert!(validate_pnr_number("12345").is_err());
        assert!(validate_pnr_number("412345678A").is_err());
    }
}
