use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::schedule::ist_now;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FreshnessStatus {
    Fresh,
    Stale,
    OfflineReference,
    Unverified,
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
    #[error("Train data provider unavailable: {reason}")]
    ProviderUnavailable { reason: String },
}

pub trait TrainDataProvider: Send + Sync {
    fn provider_id(&self) -> &'static str;
    fn provider_name(&self) -> &'static str;
    fn is_live_provider(&self) -> bool;
    fn lookup_train(
        &self,
        train_number: &str,
    ) -> Result<Option<TrainScheduleInfo>, TrainProviderError>;
}

pub fn validate_five_digit_train_number(train_number: &str) -> Result<String, TrainProviderError> {
    let trimmed = train_number.trim();
    if trimmed.len() == 5 && trimmed.chars().all(|c| c.is_ascii_digit()) {
        Ok(trimmed.to_string())
    } else {
        Err(TrainProviderError::InvalidTrainNumber)
    }
}

/// Offline reference fixture provider for development, deterministic testing,
/// and demonstrating route-aware validation without scraping IRCTC or calling
/// undocumented endpoints. Clearly labelled `is_live = false`.
pub struct ReferenceFixtureProvider;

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

    fn lookup_train(
        &self,
        train_number: &str,
    ) -> Result<Option<TrainScheduleInfo>, TrainProviderError> {
        let num = validate_five_digit_train_number(train_number)?;
        let retrieved_at_ist = ist_now().to_rfc3339();
        let source = self.provider_name().to_string();

        let info = match num.as_str() {
            "12301" => Some(TrainScheduleInfo {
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
                source,
                retrieved_at_ist,
                freshness: FreshnessStatus::OfflineReference,
                is_live: false,
            }),
            "12951" => Some(TrainScheduleInfo {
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
                source,
                retrieved_at_ist,
                freshness: FreshnessStatus::OfflineReference,
                is_live: false,
            }),
            "12002" => Some(TrainScheduleInfo {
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
            }),
            _ => None,
        };

        Ok(info)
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

    struct FailingProvider;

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

        fn lookup_train(
            &self,
            _train_number: &str,
        ) -> Result<Option<TrainScheduleInfo>, TrainProviderError> {
            Err(TrainProviderError::ProviderUnavailable {
                reason: "Network timeout".to_string(),
            })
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
    fn provider_failure_falls_back_gracefully_to_manual_mode() {
        let provider = FailingProvider;
        let res = lookup_with_fallback(&provider, "12301");
        assert!(res.schedule.is_none());
        assert!(res.manual_fallback_required);
        assert!(res.notice.contains("Manual entry fallback active"));
    }
}
