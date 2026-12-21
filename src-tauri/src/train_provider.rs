use std::collections::VecDeque;
use std::fmt;
use std::sync::Mutex;

use chrono::{DateTime, Duration};
use chrono_tz::Asia::Kolkata;
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::schedule::ist_now;

pub const DEFAULT_CACHE_TTL_MINUTES: i64 = 24 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FreshnessStatus {
    Live,
    Cached,
    Stale,
    OfflineReference,
    Unverified,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderCapabilities {
    pub supports_station_search: bool,
    pub supports_train_search: bool,
    pub supports_train_routes: bool,
    pub supports_running_status: bool,
    pub supports_seat_availability: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProviderHealth {
    Healthy,
    Degraded,
    OfflineReference,
    Unconfigured,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderMetadata {
    pub provider_id: String,
    pub provider_name: String,
    pub documentation_url: Option<String>,
    pub is_live: bool,
    pub freshness_window_minutes: i64,
    pub capabilities: ProviderCapabilities,
    pub health_status: ProviderHealth,
    pub credentials_configured: bool,
    pub status_note: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ProviderConfig {
    pub api_url: Option<String>,
    pub api_key: Option<String>,
    pub timeout_ms: u64,
    pub max_retries: u32,
    pub base_backoff_ms: u64,
    pub rate_limit_per_minute: u32,
    pub cache_ttl_minutes: i64,
}

impl Default for ProviderConfig {
    fn default() -> Self {
        Self {
            api_url: None,
            api_key: None,
            timeout_ms: 8_000,
            max_retries: 2,
            base_backoff_ms: 250,
            rate_limit_per_minute: 30,
            cache_ttl_minutes: DEFAULT_CACHE_TTL_MINUTES,
        }
    }
}

impl fmt::Debug for ProviderConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderConfig")
            .field("api_url", &self.api_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("timeout_ms", &self.timeout_ms)
            .field("max_retries", &self.max_retries)
            .field("base_backoff_ms", &self.base_backoff_ms)
            .field("rate_limit_per_minute", &self.rate_limit_per_minute)
            .field("cache_ttl_minutes", &self.cache_ttl_minutes)
            .finish()
    }
}

impl ProviderConfig {
    pub fn from_env() -> Self {
        let api_url = std::env::var("TATKALX_RAILWAY_API_URL")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let api_key = std::env::var("TATKALX_RAILWAY_API_KEY")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Self {
            api_url,
            api_key,
            ..Self::default()
        }
    }

    pub fn is_configured(&self) -> bool {
        self.api_url.is_some() && self.api_key.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteStop {
    pub sequence: u32,
    pub station_code: String,
    pub station_name: String,
    pub arrival_time: Option<String>,
    pub departure_time: Option<String>,
    pub day_offset: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrainScheduleInfo {
    pub train_number: String,
    pub train_name: String,
    pub origin_station: String,
    pub destination_station: String,
    pub route: Vec<RouteStop>,
    pub operating_days: Option<Vec<String>>,
    pub origin_departure_time: Option<String>,
    pub source: String,
    pub retrieved_at_ist: String,
    pub freshness: FreshnessStatus,
    pub is_live: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrainSearchQuery {
    #[serde(default)]
    pub train_number: String,
    #[serde(default)]
    pub train_name: String,
    #[serde(default)]
    pub from_station: String,
    #[serde(default)]
    pub to_station: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrainSearchResult {
    pub train_number: String,
    pub train_name: String,
    pub origin_station: String,
    pub destination_station: String,
    pub source: String,
    pub freshness: FreshnessStatus,
    pub is_live: bool,
    pub retrieved_at_ist: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrainSearchResponse {
    pub results: Vec<TrainSearchResult>,
    pub provider: ProviderMetadata,
    pub manual_fallback_required: bool,
    pub notice: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningStatusInfo {
    pub train_number: String,
    pub last_reported_station: Option<String>,
    pub delay_minutes: Option<i32>,
    pub expected_arrival_ist: Option<String>,
    pub expected_departure_ist: Option<String>,
    pub updated_at_ist: String,
    pub source: String,
    pub freshness: FreshnessStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrainLookupResponse {
    pub train_number: String,
    pub schedule: Option<TrainScheduleInfo>,
    pub provider_id: String,
    pub provider_name: String,
    pub is_live: bool,
    pub manual_fallback_required: bool,
    pub notice: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum TrainProviderError {
    #[error("Train number must be exactly 5 digits.")]
    InvalidTrainNumber,
    #[error("Provider authentication failed (verify API key configuration).")]
    AuthenticationFailed,
    #[error("Train data provider timed out after {timeout_ms}ms.")]
    Timeout { timeout_ms: u64 },
    #[error("Rate limit exceeded; retry after {retry_after_secs}s.")]
    RateLimited { retry_after_secs: u64 },
    #[error("Malformed provider response: {reason}")]
    MalformedResponse { reason: String },
    #[error("Provider does not support capability '{capability}'.")]
    CapabilityUnsupported { capability: String },
    #[error("Train data provider unavailable: {reason}")]
    ProviderUnavailable { reason: String },
}

pub trait TrainDataProvider: Send + Sync {
    fn provider_id(&self) -> &'static str;
    fn provider_name(&self) -> &'static str;
    fn is_live_provider(&self) -> bool;
    fn capabilities(&self) -> ProviderCapabilities;
    fn metadata(&self) -> ProviderMetadata {
        ProviderMetadata {
            provider_id: self.provider_id().to_string(),
            provider_name: self.provider_name().to_string(),
            documentation_url: None,
            is_live: self.is_live_provider(),
            freshness_window_minutes: DEFAULT_CACHE_TTL_MINUTES,
            capabilities: self.capabilities(),
            health_status: if self.is_live_provider() {
                ProviderHealth::Healthy
            } else {
                ProviderHealth::OfflineReference
            },
            credentials_configured: external_provider_key_configured(),
            status_note: if self.is_live_provider() {
                "Authorized live railway data provider active.".to_string()
            } else {
                "Offline reference mode (no free authorized public CRIS/IRCTC API available). Confirm schedules against official IRCTC.".to_string()
            },
        }
    }

    fn search_trains(
        &self,
        query: &TrainSearchQuery,
    ) -> Result<Vec<TrainSearchResult>, TrainProviderError>;

    fn lookup_train(
        &self,
        train_number: &str,
    ) -> Result<Option<TrainScheduleInfo>, TrainProviderError>;

    fn lookup_running_status(
        &self,
        _train_number: &str,
        _journey_date: &str,
    ) -> Result<Option<RunningStatusInfo>, TrainProviderError> {
        Err(TrainProviderError::CapabilityUnsupported {
            capability: "running_status".to_string(),
        })
    }
}

pub fn validate_five_digit_train_number(train_number: &str) -> Result<String, TrainProviderError> {
    let trimmed = train_number.trim();
    if trimmed.len() == 5 && trimmed.chars().all(|c| c.is_ascii_digit()) {
        Ok(trimmed.to_string())
    } else {
        Err(TrainProviderError::InvalidTrainNumber)
    }
}

/// Sanitizes untrusted external/provider strings by removing control characters,
/// collapsing outer whitespace, and bounding length.
pub fn sanitize_provider_text(input: &str, max_len: usize) -> String {
    let cleaned: String = input
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string();
    cleaned.chars().take(max_len).collect()
}

/// Validates that route stops are non-empty, strictly ordered by `sequence`,
/// and have non-empty station codes.
pub fn validate_route_stops(stops: Vec<RouteStop>) -> Result<Vec<RouteStop>, TrainProviderError> {
    if stops.len() < 2 {
        return Err(TrainProviderError::MalformedResponse {
            reason: "Route must contain at least origin and destination stops.".to_string(),
        });
    }
    let mut normalized = Vec::with_capacity(stops.len());
    let mut prev_seq = 0u32;
    for s in stops {
        let code = sanitize_provider_text(&s.station_code, 10).to_uppercase();
        let name = sanitize_provider_text(&s.station_name, 100);
        if code.is_empty() || name.is_empty() || s.sequence <= prev_seq {
            return Err(TrainProviderError::MalformedResponse {
                reason: "Route stop has invalid code, name, or non-monotonic sequence.".to_string(),
            });
        }
        prev_seq = s.sequence;
        normalized.push(RouteStop {
            sequence: s.sequence,
            station_code: code,
            station_name: name,
            arrival_time: s.arrival_time.map(|v| sanitize_provider_text(&v, 16)),
            departure_time: s.departure_time.map(|v| sanitize_provider_text(&v, 16)),
            day_offset: s.day_offset,
        });
    }
    Ok(normalized)
}

/// Evaluates cache freshness in `Asia/Kolkata` against `ttl_minutes`.
pub fn evaluate_cache_freshness(
    retrieved_at_ist: &str,
    now_ist: DateTime<Tz>,
    ttl_minutes: i64,
) -> FreshnessStatus {
    let Ok(parsed) = DateTime::parse_from_rfc3339(retrieved_at_ist) else {
        return FreshnessStatus::Stale;
    };
    let retrieved_ist = parsed.with_timezone(&Kolkata);
    let age = now_ist.signed_duration_since(retrieved_ist);
    if age < Duration::zero() || age > Duration::minutes(ttl_minutes) {
        FreshnessStatus::Stale
    } else {
        FreshnessStatus::Cached
    }
}

/// Reports whether optional authorized external provider environment variables
/// (`TATKALX_RAILWAY_API_URL`, `TATKALX_RAILWAY_API_KEY`) are configured without
/// ever returning or logging the secret key itself.
pub fn external_provider_key_configured() -> bool {
    ProviderConfig::from_env().is_configured()
}

pub fn redact_api_key_in_text(input: &str, api_key: Option<&str>) -> String {
    let mut out = input.to_string();
    if let Some(key) = api_key {
        let trimmed = key.trim();
        if !trimmed.is_empty() {
            out = out.replace(trimmed, "[REDACTED]");
        }
    }
    out
}

pub struct SlidingWindowRateLimiter {
    max_requests: usize,
    window: std::time::Duration,
    timestamps: Mutex<VecDeque<std::time::Instant>>,
}

impl SlidingWindowRateLimiter {
    pub fn new(max_requests: usize, window: std::time::Duration) -> Self {
        Self {
            max_requests: max_requests.max(1),
            window,
            timestamps: Mutex::new(VecDeque::new()),
        }
    }

    pub fn try_acquire_at(&self, now: std::time::Instant) -> Result<(), TrainProviderError> {
        let mut guard =
            self.timestamps
                .lock()
                .map_err(|_| TrainProviderError::ProviderUnavailable {
                    reason: "Rate limiter lock poisoned.".to_string(),
                })?;
        while let Some(&front) = guard.front() {
            if now.duration_since(front) >= self.window {
                guard.pop_front();
            } else {
                break;
            }
        }
        if guard.len() >= self.max_requests {
            let oldest = guard.front().copied().unwrap_or(now);
            let remaining = self
                .window
                .saturating_sub(now.duration_since(oldest))
                .as_secs()
                .max(1);
            return Err(TrainProviderError::RateLimited {
                retry_after_secs: remaining,
            });
        }
        guard.push_back(now);
        Ok(())
    }
}

pub fn execute_with_retry<T, F, S>(
    max_retries: u32,
    base_backoff_ms: u64,
    mut op: F,
    mut sleep_fn: S,
) -> Result<T, TrainProviderError>
where
    F: FnMut() -> Result<T, TrainProviderError>,
    S: FnMut(u64),
{
    let mut attempt = 0u32;
    loop {
        match op() {
            Ok(val) => return Ok(val),
            Err(err) => {
                let retryable = matches!(
                    err,
                    TrainProviderError::Timeout { .. }
                        | TrainProviderError::RateLimited { .. }
                        | TrainProviderError::ProviderUnavailable { .. }
                );
                if !retryable || attempt >= max_retries {
                    return Err(err);
                }
                let backoff_ms = match err {
                    TrainProviderError::RateLimited { retry_after_secs } => {
                        retry_after_secs.saturating_mul(1000)
                    }
                    _ => base_backoff_ms.saturating_mul(1u64 << attempt.min(6)),
                };
                sleep_fn(backoff_ms);
                attempt += 1;
            }
        }
    }
}

/// Offline reference fixture provider for development, deterministic testing,
/// and demonstrating route-aware validation without scraping IRCTC or calling
/// undocumented endpoints. Clearly labelled `is_live = false`.
pub struct ReferenceFixtureProvider;

impl ReferenceFixtureProvider {
    fn all_fixtures(&self) -> Vec<TrainScheduleInfo> {
        let retrieved_at_ist = ist_now().to_rfc3339();
        let source = self.provider_name().to_string();

        vec![
            TrainScheduleInfo {
                train_number: "12301".to_string(),
                train_name: "Howrah - New Delhi Rajdhani Express".to_string(),
                origin_station: "HWH".to_string(),
                destination_station: "NDLS".to_string(),
                route: vec![
                    stop(1, "HWH", "Howrah Junction", None, Some("16:50"), 0),
                    stop(
                        2,
                        "DHN",
                        "Dhanbad Junction",
                        Some("19:45"),
                        Some("19:50"),
                        0,
                    ),
                    stop(3, "GAYA", "Gaya Junction", Some("22:20"), Some("22:25"), 0),
                    stop(
                        4,
                        "DDU",
                        "Pt. Deen Dayal Upadhyaya Junction",
                        Some("00:55"),
                        Some("01:05"),
                        1,
                    ),
                    stop(
                        5,
                        "PRYJ",
                        "Prayagraj Junction",
                        Some("02:45"),
                        Some("02:50"),
                        1,
                    ),
                    stop(6, "CNB", "Kanpur Central", Some("04:50"), Some("04:55"), 1),
                    stop(7, "NDLS", "New Delhi", Some("10:05"), None, 1),
                ],
                operating_days: Some(vec![
                    "Mon".into(),
                    "Tue".into(),
                    "Wed".into(),
                    "Thu".into(),
                    "Fri".into(),
                    "Sat".into(),
                ]),
                origin_departure_time: Some("16:50".to_string()),
                source: source.clone(),
                retrieved_at_ist: retrieved_at_ist.clone(),
                freshness: FreshnessStatus::OfflineReference,
                is_live: false,
            },
            TrainScheduleInfo {
                train_number: "12302".to_string(),
                train_name: "New Delhi - Howrah Rajdhani Express".to_string(),
                origin_station: "NDLS".to_string(),
                destination_station: "HWH".to_string(),
                route: vec![
                    stop(1, "NDLS", "New Delhi", None, Some("16:50"), 0),
                    stop(2, "CNB", "Kanpur Central", Some("21:35"), Some("21:40"), 0),
                    stop(
                        3,
                        "PRYJ",
                        "Prayagraj Junction",
                        Some("23:40"),
                        Some("23:45"),
                        0,
                    ),
                    stop(
                        4,
                        "DDU",
                        "Pt. Deen Dayal Upadhyaya Junction",
                        Some("01:25"),
                        Some("01:35"),
                        1,
                    ),
                    stop(5, "GAYA", "Gaya Junction", Some("03:45"), Some("03:50"), 1),
                    stop(
                        6,
                        "DHN",
                        "Dhanbad Junction",
                        Some("06:15"),
                        Some("06:20"),
                        1,
                    ),
                    stop(7, "HWH", "Howrah Junction", Some("09:55"), None, 1),
                ],
                operating_days: Some(vec![
                    "Mon".into(),
                    "Tue".into(),
                    "Wed".into(),
                    "Thu".into(),
                    "Fri".into(),
                    "Sun".into(),
                ]),
                origin_departure_time: Some("16:50".to_string()),
                source: source.clone(),
                retrieved_at_ist: retrieved_at_ist.clone(),
                freshness: FreshnessStatus::OfflineReference,
                is_live: false,
            },
            TrainScheduleInfo {
                train_number: "12951".to_string(),
                train_name: "Mumbai Central - New Delhi Tejas Rajdhani".to_string(),
                origin_station: "MMCT".to_string(),
                destination_station: "NDLS".to_string(),
                route: vec![
                    stop(1, "MMCT", "Mumbai Central", None, Some("17:00"), 0),
                    stop(2, "BVI", "Borivali", Some("17:22"), Some("17:24"), 0),
                    stop(3, "ST", "Surat", Some("19:43"), Some("19:48"), 0),
                    stop(
                        4,
                        "BRC",
                        "Vadodara Junction",
                        Some("21:06"),
                        Some("21:16"),
                        0,
                    ),
                    stop(5, "RTM", "Ratlam Junction", Some("00:25"), Some("00:28"), 1),
                    stop(6, "KOTA", "Kota Junction", Some("03:15"), Some("03:25"), 1),
                    stop(7, "NDLS", "New Delhi", Some("08:32"), None, 1),
                ],
                operating_days: Some(vec![
                    "Mon".into(),
                    "Tue".into(),
                    "Wed".into(),
                    "Thu".into(),
                    "Fri".into(),
                    "Sat".into(),
                    "Sun".into(),
                ]),
                origin_departure_time: Some("17:00".to_string()),
                source: source.clone(),
                retrieved_at_ist: retrieved_at_ist.clone(),
                freshness: FreshnessStatus::OfflineReference,
                is_live: false,
            },
            TrainScheduleInfo {
                train_number: "12002".to_string(),
                train_name: "New Delhi - Rani Kamalapati Shatabdi Express".to_string(),
                origin_station: "NDLS".to_string(),
                destination_station: "RKMP".to_string(),
                route: vec![
                    stop(1, "NDLS", "New Delhi", None, Some("06:00"), 0),
                    stop(2, "AGC", "Agra Cantt", Some("07:50"), Some("07:55"), 0),
                    stop(
                        3,
                        "GWL",
                        "Gwalior Junction",
                        Some("09:10"),
                        Some("09:15"),
                        0,
                    ),
                    stop(
                        4,
                        "VGLJ",
                        "Virangana Lakshmibai Jhansi",
                        Some("10:35"),
                        Some("10:43"),
                        0,
                    ),
                    stop(5, "BPL", "Bhopal Junction", Some("14:05"), Some("14:10"), 0),
                    stop(6, "RKMP", "Rani Kamalapati", Some("14:25"), None, 0),
                ],
                operating_days: Some(vec![
                    "Mon".into(),
                    "Tue".into(),
                    "Wed".into(),
                    "Thu".into(),
                    "Fri".into(),
                    "Sat".into(),
                    "Sun".into(),
                ]),
                origin_departure_time: Some("06:00".to_string()),
                source,
                retrieved_at_ist,
                freshness: FreshnessStatus::OfflineReference,
                is_live: false,
            },
        ]
    }
}

impl TrainDataProvider for ReferenceFixtureProvider {
    fn provider_id(&self) -> &'static str {
        "tatkalx-offline-reference"
    }

    fn provider_name(&self) -> &'static str {
        "TatkalX Illustrative Offline Reference Fixtures (Non-Authoritative)"
    }

    fn is_live_provider(&self) -> bool {
        false
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_station_search: true,
            supports_train_search: true,
            supports_train_routes: true,
            supports_running_status: false,
            supports_seat_availability: false,
        }
    }

    fn search_trains(
        &self,
        query: &TrainSearchQuery,
    ) -> Result<Vec<TrainSearchResult>, TrainProviderError> {
        let num_q = query.train_number.trim();
        let name_q = query.train_name.trim().to_lowercase();
        let from_q = query.from_station.trim().to_uppercase();
        let to_q = query.to_station.trim().to_uppercase();

        let results = self
            .all_fixtures()
            .into_iter()
            .filter(|t| {
                if !num_q.is_empty() && !t.train_number.contains(num_q) {
                    return false;
                }
                if !name_q.is_empty() && !t.train_name.to_lowercase().contains(&name_q) {
                    return false;
                }
                if !from_q.is_empty() && !to_q.is_empty() {
                    let from_pos = t.route.iter().position(|s| s.station_code == from_q);
                    let to_pos = t.route.iter().position(|s| s.station_code == to_q);
                    return matches!((from_pos, to_pos), (Some(f), Some(d)) if f < d);
                }
                if !from_q.is_empty() && !t.route.iter().any(|s| s.station_code == from_q) {
                    return false;
                }
                if !to_q.is_empty() && !t.route.iter().any(|s| s.station_code == to_q) {
                    return false;
                }
                true
            })
            .map(|t| TrainSearchResult {
                train_number: t.train_number,
                train_name: t.train_name,
                origin_station: t.origin_station,
                destination_station: t.destination_station,
                source: t.source,
                freshness: t.freshness,
                is_live: t.is_live,
                retrieved_at_ist: t.retrieved_at_ist,
            })
            .collect();
        Ok(results)
    }

    fn lookup_train(
        &self,
        train_number: &str,
    ) -> Result<Option<TrainScheduleInfo>, TrainProviderError> {
        let num = validate_five_digit_train_number(train_number)?;
        Ok(self
            .all_fixtures()
            .into_iter()
            .find(|t| t.train_number == num))
    }
}

fn stop(
    sequence: u32,
    code: &str,
    name: &str,
    arrival: Option<&str>,
    departure: Option<&str>,
    day_offset: u8,
) -> RouteStop {
    RouteStop {
        sequence,
        station_code: code.to_string(),
        station_name: name.to_string(),
        arrival_time: arrival.map(str::to_string),
        departure_time: departure.map(str::to_string),
        day_offset,
    }
}

pub fn search_with_fallback(
    provider: &dyn TrainDataProvider,
    query: &TrainSearchQuery,
) -> TrainSearchResponse {
    let meta = provider.metadata();
    match provider.search_trains(query) {
        Ok(results) => {
            let notice = if results.is_empty() {
                "No matching trains found in the active provider. Enter train details manually and confirm against official IRCTC.".to_string()
            } else if !meta.is_live {
                "Showing offline reference trains (non-live). Confirm originating departure date and route against official IRCTC.".to_string()
            } else {
                "Showing verified results from authorized provider.".to_string()
            };
            TrainSearchResponse {
                manual_fallback_required: results.is_empty(),
                results,
                provider: meta,
                notice,
            }
        }
        Err(e) => TrainSearchResponse {
            results: Vec::new(),
            provider: meta,
            manual_fallback_required: true,
            notice: format!("{e} Manual entry fallback active."),
        },
    }
}

pub fn lookup_with_fallback(
    provider: &dyn TrainDataProvider,
    train_number: &str,
) -> TrainLookupResponse {
    match provider.lookup_train(train_number) {
        Ok(Some(schedule)) => {
            let notice = if schedule.freshness == FreshnessStatus::Stale {
                "Cached schedule is stale; verify departure date/time against official IRCTC before arming Automatic Mode.".to_string()
            } else if !schedule.is_live {
                "Loaded illustrative offline reference data (non-live, non-authoritative). Confirm route and originating departure date against official IRCTC.".to_string()
            } else {
                "Loaded from authorized train data provider.".to_string()
            };
            TrainLookupResponse {
                train_number: schedule.train_number.clone(),
                schedule: Some(schedule),
                provider_id: provider.provider_id().to_string(),
                provider_name: provider.provider_name().to_string(),
                is_live: provider.is_live_provider(),
                manual_fallback_required: false,
                notice,
            }
        }
        Ok(None) => TrainLookupResponse {
            train_number: train_number.trim().to_string(),
            schedule: None,
            provider_id: provider.provider_id().to_string(),
            provider_name: provider.provider_name().to_string(),
            is_live: provider.is_live_provider(),
            manual_fallback_required: true,
            notice: "Train not found in local reference directory. Enter route and originating departure date manually and confirm.".to_string(),
        },
        Err(e) => TrainLookupResponse {
            train_number: train_number.trim().to_string(),
            schedule: None,
            provider_id: provider.provider_id().to_string(),
            provider_name: provider.provider_name().to_string(),
            is_live: provider.is_live_provider(),
            manual_fallback_required: true,
            notice: format!("{e} Manual entry fallback active."),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    struct FailingProvider {
        err: TrainProviderError,
    }

    impl TrainDataProvider for FailingProvider {
        fn provider_id(&self) -> &'static str {
            "failing-mock"
        }

        fn provider_name(&self) -> &'static str {
            "Failing Mock Provider"
        }

        fn is_live_provider(&self) -> bool {
            false
        }

        fn capabilities(&self) -> ProviderCapabilities {
            ProviderCapabilities {
                supports_station_search: false,
                supports_train_search: true,
                supports_train_routes: true,
                supports_running_status: false,
                supports_seat_availability: false,
            }
        }

        fn search_trains(
            &self,
            _query: &TrainSearchQuery,
        ) -> Result<Vec<TrainSearchResult>, TrainProviderError> {
            Err(self.err.clone_for_test())
        }

        fn lookup_train(
            &self,
            _train_number: &str,
        ) -> Result<Option<TrainScheduleInfo>, TrainProviderError> {
            Err(self.err.clone_for_test())
        }
    }

    impl TrainProviderError {
        fn clone_for_test(&self) -> Self {
            match self {
                Self::InvalidTrainNumber => Self::InvalidTrainNumber,
                Self::AuthenticationFailed => Self::AuthenticationFailed,
                Self::Timeout { timeout_ms } => Self::Timeout {
                    timeout_ms: *timeout_ms,
                },
                Self::RateLimited { retry_after_secs } => Self::RateLimited {
                    retry_after_secs: *retry_after_secs,
                },
                Self::MalformedResponse { reason } => Self::MalformedResponse {
                    reason: reason.clone(),
                },
                Self::CapabilityUnsupported { capability } => Self::CapabilityUnsupported {
                    capability: capability.clone(),
                },
                Self::ProviderUnavailable { reason } => Self::ProviderUnavailable {
                    reason: reason.clone(),
                },
            }
        }
    }

    #[test]
    fn reference_provider_returns_ordered_route_with_provenance() {
        let provider = ReferenceFixtureProvider;
        let res = lookup_with_fallback(&provider, "12301");
        let schedule = res.schedule.expect("12301 should exist");
        assert_eq!(schedule.origin_station, "HWH");
        assert_eq!(schedule.destination_station, "NDLS");
        assert_eq!(schedule.freshness, FreshnessStatus::OfflineReference);
        assert!(!schedule.is_live);
        assert!(schedule
            .route
            .windows(2)
            .all(|w| w[0].sequence < w[1].sequence));
    }

    #[test]
    fn searches_trains_by_number_name_and_directed_route() {
        let provider = ReferenceFixtureProvider;
        let by_name = search_with_fallback(
            &provider,
            &TrainSearchQuery {
                train_name: "shatabdi".to_string(),
                ..Default::default()
            },
        );
        assert_eq!(by_name.results.len(), 1);
        assert_eq!(by_name.results[0].train_number, "12002");

        // Directed route: PRYJ -> NDLS matches 12301 (not 12302 which runs NDLS -> HWH)
        let by_route = search_with_fallback(
            &provider,
            &TrainSearchQuery {
                from_station: "PRYJ".to_string(),
                to_station: "NDLS".to_string(),
                ..Default::default()
            },
        );
        assert_eq!(by_route.results.len(), 1);
        assert_eq!(by_route.results[0].train_number, "12301");
    }

    #[test]
    fn handles_provider_timeout_malformed_and_unsupported_capabilities() {
        let timeout_provider = FailingProvider {
            err: TrainProviderError::Timeout { timeout_ms: 5000 },
        };
        let res = lookup_with_fallback(&timeout_provider, "12301");
        assert!(res.schedule.is_none());
        assert!(res.manual_fallback_required);
        assert!(res.notice.contains("timed out"));

        let bad_stops = vec![
            stop(2, "NDLS", "New Delhi", None, None, 0),
            stop(1, "HWH", "Howrah", None, None, 0),
        ];
        assert!(matches!(
            validate_route_stops(bad_stops),
            Err(TrainProviderError::MalformedResponse { .. })
        ));

        let ref_provider = ReferenceFixtureProvider;
        assert!(!ref_provider.capabilities().supports_running_status);
        assert!(!ref_provider.capabilities().supports_seat_availability);
        assert!(matches!(
            ref_provider.lookup_running_status("12301", "2026-12-20"),
            Err(TrainProviderError::CapabilityUnsupported { .. })
        ));
    }

    #[test]
    fn evaluates_cache_freshness_and_staleness_in_ist() {
        let now = Kolkata.with_ymd_and_hms(2026, 12, 16, 12, 0, 0).unwrap();
        let fresh_ts = Kolkata.with_ymd_and_hms(2026, 12, 16, 10, 0, 0).unwrap();
        let stale_ts = Kolkata.with_ymd_and_hms(2026, 12, 14, 10, 0, 0).unwrap();

        assert_eq!(
            evaluate_cache_freshness(&fresh_ts.to_rfc3339(), now, DEFAULT_CACHE_TTL_MINUTES),
            FreshnessStatus::Cached
        );
        assert_eq!(
            evaluate_cache_freshness(&stale_ts.to_rfc3339(), now, DEFAULT_CACHE_TTL_MINUTES),
            FreshnessStatus::Stale
        );
        assert_eq!(
            evaluate_cache_freshness("not-a-timestamp", now, DEFAULT_CACHE_TTL_MINUTES),
            FreshnessStatus::Stale
        );
    }

    #[test]
    fn sanitizes_untrusted_provider_strings() {
        let dirty = "  Howrah\n\r\tExpress\0  ";
        assert_eq!(sanitize_provider_text(dirty, 50), "HowrahExpress");
    }

    #[test]
    fn redacts_api_key_in_debug_and_error_text() {
        let cfg = ProviderConfig {
            api_url: Some("https://api.example.test/v1".into()),
            api_key: Some("super-secret-rail-key-999".into()),
            ..ProviderConfig::default()
        };
        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains("super-secret-rail-key-999"));
        assert!(dbg.contains("[REDACTED]"));

        let err_msg = "HTTP 401 for key=super-secret-rail-key-999";
        let sanitized = redact_api_key_in_text(err_msg, cfg.api_key.as_deref());
        assert_eq!(sanitized, "HTTP 401 for key=[REDACTED]");
    }

    #[test]
    fn sliding_window_rate_limiter_enforces_limit_and_resets() {
        let limiter = SlidingWindowRateLimiter::new(2, std::time::Duration::from_secs(60));
        let t0 = std::time::Instant::now();
        assert!(limiter.try_acquire_at(t0).is_ok());
        assert!(limiter
            .try_acquire_at(t0 + std::time::Duration::from_secs(10))
            .is_ok());
        assert!(matches!(
            limiter.try_acquire_at(t0 + std::time::Duration::from_secs(20)),
            Err(TrainProviderError::RateLimited { .. })
        ));
        assert!(limiter
            .try_acquire_at(t0 + std::time::Duration::from_secs(61))
            .is_ok());
    }

    #[test]
    fn retry_uses_exponential_backoff_and_does_not_retry_auth_errors() {
        let mut attempts = 0u32;
        let mut sleeps = Vec::new();
        let res = execute_with_retry(
            2,
            100,
            || {
                attempts += 1;
                if attempts < 3 {
                    Err(TrainProviderError::Timeout { timeout_ms: 500 })
                } else {
                    Ok("recovered")
                }
            },
            |ms| sleeps.push(ms),
        );
        assert_eq!(res.unwrap(), "recovered");
        assert_eq!(attempts, 3);
        assert_eq!(sleeps, vec![100, 200]);

        let mut auth_attempts = 0u32;
        let auth_res: Result<(), TrainProviderError> = execute_with_retry(
            3,
            100,
            || {
                auth_attempts += 1;
                Err(TrainProviderError::AuthenticationFailed)
            },
            |_| {},
        );
        assert_eq!(auth_attempts, 1);
        assert_eq!(
            auth_res.unwrap_err(),
            TrainProviderError::AuthenticationFailed
        );
    }
}
