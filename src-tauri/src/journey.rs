use chrono::{NaiveDate, NaiveTime};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::train_provider::{FreshnessStatus, TrainScheduleInfo};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TravelClass {
    #[serde(rename = "1A")]
    FirstAc,
    #[serde(rename = "FC")]
    FirstClass,
    #[serde(rename = "EC")]
    ExecutiveClass,
    #[serde(rename = "2A")]
    SecondAc,
    #[serde(rename = "3A")]
    ThirdAc,
    #[serde(rename = "3E")]
    ThirdAcEconomy,
    #[serde(rename = "CC")]
    ChairCar,
    #[serde(rename = "SL")]
    Sleeper,
    #[serde(rename = "2S")]
    SecondSitting,
}

pub const MAX_TATKAL_PASSENGERS: usize = 4;

impl TravelClass {
    /// Tatkal eligibility policy reconciled with the official IRCTC Tatkal FAQ
    /// (`https://contents.irctc.co.in/en/TatkalFaq.html`):
    /// - `1A` (First AC) and `EC` (Executive Class) are excluded.
    /// - `FC` (First Class) is included in the Non-AC 11:00 AM IST opening list
    ///   (note: some older booking-guide tables list `1A, FC, EC` together, so TatkalX
    ///   follows the explicit FAQ exclusion for `1A`/`EC` and Non-AC `11:00 AM` for `FC`).
    /// - Supported AC classes (10:00 AM IST): `2A`, `3A`, `3E`, `CC`.
    /// - Supported Non-AC classes (11:00 AM IST): `SL`, `FC`, `2S`.
    pub fn supports_tatkal(self) -> bool {
        matches!(
            self,
            TravelClass::SecondAc
                | TravelClass::ThirdAc
                | TravelClass::ThirdAcEconomy
                | TravelClass::ChairCar
                | TravelClass::Sleeper
                | TravelClass::FirstClass
                | TravelClass::SecondSitting
        )
    }

    pub fn is_ac(self) -> bool {
        matches!(
            self,
            TravelClass::FirstAc
                | TravelClass::ExecutiveClass
                | TravelClass::SecondAc
                | TravelClass::ThirdAc
                | TravelClass::ThirdAcEconomy
                | TravelClass::ChairCar
        )
    }

    pub fn code(self) -> &'static str {
        match self {
            TravelClass::FirstAc => "1A",
            TravelClass::FirstClass => "FC",
            TravelClass::ExecutiveClass => "EC",
            TravelClass::SecondAc => "2A",
            TravelClass::ThirdAc => "3A",
            TravelClass::ThirdAcEconomy => "3E",
            TravelClass::ChairCar => "CC",
            TravelClass::Sleeper => "SL",
            TravelClass::SecondSitting => "2S",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Gender {
    Male,
    Female,
    Transgender,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Passenger {
    pub id: String,
    pub name: String,
    pub age: u8,
    pub gender: Gender,
    #[serde(default = "default_berth")]
    pub berth: String,
}

fn default_berth() -> String {
    "No preference".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Journey {
    pub id: String,
    #[serde(default)]
    pub label: String,
    pub train_number: String,
    pub train_name: String,
    pub from: String,
    pub to: String,
    pub journey_date: String,
    #[serde(default)]
    pub origin_departure_date: Option<String>,
    #[serde(default)]
    pub origin_departure_time: Option<String>,
    #[serde(default)]
    pub boarding_station: Option<String>,
    #[serde(default)]
    pub boarding_date: Option<String>,
    #[serde(default)]
    pub origin_date_confirmed: bool,
    #[serde(default)]
    pub route_confirmed: bool,
    pub travel_class: TravelClass,
    #[serde(default)]
    pub passengers: Vec<Passenger>,
    #[serde(default)]
    pub automatic_mode: bool,
    #[serde(default = "default_lead_time")]
    pub lead_time_minutes: u32,
    pub created_at: i64,
}

fn default_lead_time() -> u32 {
    10
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum JourneyError {
    #[error("Journey id is required.")]
    MissingId,
    #[error("Train number must be exactly 5 digits.")]
    InvalidTrainNumber,
    #[error("Train name is required.")]
    MissingTrainName,
    #[error("From and To stations are required.")]
    MissingStation,
    #[error("From and To stations must be different.")]
    SameStations,
    #[error("Boarding station cannot be the destination station.")]
    InvalidBoardingStation,
    #[error("Boarding station '{station}' is not on train {train_number}'s route.")]
    BoardingNotOnRoute {
        station: String,
        train_number: String,
    },
    #[error("Destination station '{station}' is not on train {train_number}'s route.")]
    DestinationNotOnRoute {
        station: String,
        train_number: String,
    },
    #[error("Boarding station '{boarding}' (stop {boarding_seq}) must occur before destination '{destination}' (stop {dest_seq}) on train {train_number}.")]
    BoardingAfterDestination {
        boarding: String,
        boarding_seq: u32,
        destination: String,
        dest_seq: u32,
        train_number: String,
    },
    #[error("Journey date must be a valid YYYY-MM-DD date.")]
    InvalidJourneyDate,
    #[error("Originating departure date must be a valid YYYY-MM-DD date.")]
    InvalidOriginDate,
    #[error("Originating departure time must be in HH:MM 24-hour format.")]
    InvalidOriginTime,
    #[error("Boarding date must be a valid YYYY-MM-DD date.")]
    InvalidBoardingDate,
    #[error("Boarding date cannot precede the train's originating departure date.")]
    BoardingBeforeOrigin,
    #[error("Ordinary Tatkal booking is not available for class {class_code}.")]
    UnsupportedTatkalClass { class_code: String },
    #[error("Lead time must be between 0 and 120 minutes.")]
    InvalidLeadTime,
    #[error("Maximum {max} passengers are allowed per Tatkal PNR (got {count}).")]
    TooManyPassengers { count: usize, max: usize },
    #[error("Passenger {index} must have a non-empty name.")]
    InvalidPassengerName { index: usize },
    #[error("Passenger {index} age must be between 1 and 120.")]
    InvalidPassengerAge { index: usize },
}

pub fn parse_optional_date(
    value: &Option<String>,
) -> Result<Option<NaiveDate>, chrono::ParseError> {
    match value.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(s) => NaiveDate::parse_from_str(s, "%Y-%m-%d").map(Some),
    }
}

pub fn parse_optional_time(
    value: &Option<String>,
) -> Result<Option<NaiveTime>, chrono::ParseError> {
    match value.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(s) => NaiveTime::parse_from_str(s, "%H:%M").map(Some),
    }
}

pub fn validate_journey(journey: &Journey) -> Result<(), JourneyError> {
    if journey.id.trim().is_empty() {
        return Err(JourneyError::MissingId);
    }
    let train_num = journey.train_number.trim();
    if train_num.len() != 5 || !train_num.chars().all(|c| c.is_ascii_digit()) {
        return Err(JourneyError::InvalidTrainNumber);
    }
    if journey.train_name.trim().is_empty() {
        return Err(JourneyError::MissingTrainName);
    }
    let from = journey.from.trim();
    let to = journey.to.trim();
    if from.is_empty() || to.is_empty() {
        return Err(JourneyError::MissingStation);
    }
    if from.eq_ignore_ascii_case(to) {
        return Err(JourneyError::SameStations);
    }
    // Note: Without authoritative train-route/timetable data, TatkalX can only verify
    // that boarding_station is distinct from the destination (`to`), not that it lies
    // between `from` and `to` in the train's travel direction.
    if let Some(boarding) = journey.boarding_station.as_deref().map(str::trim) {
        if !boarding.is_empty() && boarding.eq_ignore_ascii_case(to) {
            return Err(JourneyError::InvalidBoardingStation);
        }
    }
    NaiveDate::parse_from_str(journey.journey_date.trim(), "%Y-%m-%d")
        .map_err(|_| JourneyError::InvalidJourneyDate)?;

    let origin_date = parse_optional_date(&journey.origin_departure_date)
        .map_err(|_| JourneyError::InvalidOriginDate)?;
    parse_optional_time(&journey.origin_departure_time)
        .map_err(|_| JourneyError::InvalidOriginTime)?;
    let boarding_date = parse_optional_date(&journey.boarding_date)
        .map_err(|_| JourneyError::InvalidBoardingDate)?;

    if let (Some(od), Some(bd)) = (origin_date, boarding_date) {
        if bd < od {
            return Err(JourneyError::BoardingBeforeOrigin);
        }
    }

    if journey.automatic_mode && !journey.travel_class.supports_tatkal() {
        return Err(JourneyError::UnsupportedTatkalClass {
            class_code: journey.travel_class.code().to_string(),
        });
    }

    if journey.lead_time_minutes > 120 {
        return Err(JourneyError::InvalidLeadTime);
    }

    if journey.passengers.len() > MAX_TATKAL_PASSENGERS {
        return Err(JourneyError::TooManyPassengers {
            count: journey.passengers.len(),
            max: MAX_TATKAL_PASSENGERS,
        });
    }

    for (idx, p) in journey.passengers.iter().enumerate() {
        if p.name.trim().is_empty() {
            return Err(JourneyError::InvalidPassengerName { index: idx + 1 });
        }
        if p.age < 1 || p.age > 120 {
            return Err(JourneyError::InvalidPassengerAge { index: idx + 1 });
        }
    }

    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RouteValidationStatus {
    ProviderVerified,
    OfflineReference,
    StaleCached,
    Unverified,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteValidationReport {
    pub status: RouteValidationStatus,
    pub origin_station: String,
    pub effective_boarding_station: String,
    pub destination_station: String,
    pub boarding_day_offset: u8,
    pub freshness: FreshnessStatus,
    pub manual_confirmation_required: bool,
    pub note: String,
}

/// Validates a journey against a train's ordered route stops:
/// - Boarding station (explicit `boarding_station` or `from`) must appear on the route.
/// - Destination (`to`) must appear on the route.
/// - Boarding stop sequence must strictly precede destination stop sequence.
/// - Distinguishes the train's `origin_station` from the passenger's boarding station.
pub fn validate_journey_against_route(
    journey: &Journey,
    schedule: &TrainScheduleInfo,
) -> Result<RouteValidationReport, JourneyError> {
    validate_journey(journey)?;

    let effective_boarding = journey
        .boarding_station
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| journey.from.trim())
        .to_uppercase();
    let destination = journey.to.trim().to_uppercase();

    let boarding_stop = schedule
        .route
        .iter()
        .find(|s| s.station_code.eq_ignore_ascii_case(&effective_boarding))
        .ok_or_else(|| JourneyError::BoardingNotOnRoute {
            station: effective_boarding.clone(),
            train_number: schedule.train_number.clone(),
        })?;

    let dest_stop = schedule
        .route
        .iter()
        .find(|s| s.station_code.eq_ignore_ascii_case(&destination))
        .ok_or_else(|| JourneyError::DestinationNotOnRoute {
            station: destination.clone(),
            train_number: schedule.train_number.clone(),
        })?;

    if boarding_stop.sequence >= dest_stop.sequence {
        return Err(JourneyError::BoardingAfterDestination {
            boarding: effective_boarding,
            boarding_seq: boarding_stop.sequence,
            destination,
            dest_seq: dest_stop.sequence,
            train_number: schedule.train_number.clone(),
        });
    }

    let status = if schedule.is_live && schedule.freshness == FreshnessStatus::Live {
        RouteValidationStatus::ProviderVerified
    } else if schedule.freshness == FreshnessStatus::Stale
        || schedule.freshness == FreshnessStatus::Cached
    {
        RouteValidationStatus::StaleCached
    } else if schedule.freshness == FreshnessStatus::OfflineReference {
        RouteValidationStatus::OfflineReference
    } else {
        RouteValidationStatus::Unverified
    };

    let manual_confirmation_required = status != RouteValidationStatus::ProviderVerified;
    let status_prefix = match status {
        RouteValidationStatus::ProviderVerified => "Route verified by live provider",
        RouteValidationStatus::OfflineReference => {
            "Route matches illustrative offline reference (non-live; manual confirmation required)"
        }
        RouteValidationStatus::StaleCached => {
            "Route matches stale cached data (manual confirmation required)"
        }
        RouteValidationStatus::Unverified => "Route unverified (manual confirmation required)",
    };

    let note = if effective_boarding != schedule.origin_station {
        format!(
            "{status_prefix}: train originates at {} and passenger boards at {} (stop {}, day +{}). Tatkal opening remains based on {}'s departure date.",
            schedule.origin_station,
            effective_boarding,
            boarding_stop.sequence,
            boarding_stop.day_offset,
            schedule.origin_station
        )
    } else {
        format!(
            "{status_prefix}: {} (stop {}) -> {} (stop {}).",
            effective_boarding, boarding_stop.sequence, destination, dest_stop.sequence
        )
    };

    Ok(RouteValidationReport {
        status,
        origin_station: schedule.origin_station.clone(),
        effective_boarding_station: effective_boarding,
        destination_station: destination,
        boarding_day_offset: boarding_stop.day_offset,
        freshness: schedule.freshness,
        manual_confirmation_required,
        note,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadinessCheck {
    pub key: String,
    pub label: String,
    pub passed: bool,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JourneyReadinessReport {
    pub journey_id: String,
    pub is_ready: bool,
    pub checks: Vec<ReadinessCheck>,
    pub blocking_reasons: Vec<String>,
}

/// Evaluates whether a saved journey is fully ready for Automatic Mode Tatkal preparation.
/// Never includes passenger PII in `detail` or `blocking_reasons`.
pub fn evaluate_journey_readiness(journey: &Journey) -> JourneyReadinessReport {
    let mut checks = Vec::new();
    let mut blocking_reasons = Vec::new();

    let base_valid = validate_journey(journey);
    let fields_ok = base_valid.is_ok();
    let fields_detail = match &base_valid {
        Ok(()) => "Train number, stations, dates, and passenger fields are valid.".to_string(),
        Err(e) => e.to_string(),
    };
    if !fields_ok {
        blocking_reasons.push(fields_detail.clone());
    }
    checks.push(ReadinessCheck {
        key: "journeyFields".to_string(),
        label: "Journey & passenger validation".to_string(),
        passed: fields_ok,
        detail: fields_detail,
    });

    let pax_ok =
        !journey.passengers.is_empty() && journey.passengers.len() <= MAX_TATKAL_PASSENGERS;
    let pax_detail = if journey.passengers.is_empty() {
        "Add at least 1 passenger before booking.".to_string()
    } else if journey.passengers.len() > MAX_TATKAL_PASSENGERS {
        format!("Maximum {MAX_TATKAL_PASSENGERS} passengers allowed per Tatkal PNR.")
    } else {
        format!("{} passenger(s) configured.", journey.passengers.len())
    };
    if !pax_ok {
        blocking_reasons.push(pax_detail.clone());
    }
    checks.push(ReadinessCheck {
        key: "passengers".to_string(),
        label: "Passenger roster (1-4)".to_string(),
        passed: pax_ok,
        detail: pax_detail,
    });

    let class_ok = journey.travel_class.supports_tatkal();
    let class_detail = if class_ok {
        format!(
            "Class {} supports ordinary Tatkal.",
            journey.travel_class.code()
        )
    } else {
        format!(
            "Class {} does not support ordinary Tatkal scheduling.",
            journey.travel_class.code()
        )
    };
    if !class_ok {
        blocking_reasons.push(class_detail.clone());
    }
    checks.push(ReadinessCheck {
        key: "tatkalClass".to_string(),
        label: "Tatkal class eligibility".to_string(),
        passed: class_ok,
        detail: class_detail,
    });

    let origin_ok = journey
        .origin_departure_date
        .as_deref()
        .map(str::trim)
        .is_some_and(|s| !s.is_empty())
        && journey.origin_date_confirmed;
    let origin_detail = if origin_ok {
        "Originating-station departure date confirmed.".to_string()
    } else {
        "Confirm the train's originating-station departure date.".to_string()
    };
    if !origin_ok {
        blocking_reasons.push(origin_detail.clone());
    }
    checks.push(ReadinessCheck {
        key: "originDate".to_string(),
        label: "Originating departure date".to_string(),
        passed: origin_ok,
        detail: origin_detail,
    });

    let route_ok = journey.route_confirmed;
    let route_detail = if route_ok {
        "Train route verified or manually confirmed.".to_string()
    } else {
        "Verify or manually confirm the train route.".to_string()
    };
    if !route_ok {
        blocking_reasons.push(route_detail.clone());
    }
    checks.push(ReadinessCheck {
        key: "routeConfirmed".to_string(),
        label: "Route confirmation".to_string(),
        passed: route_ok,
        detail: route_detail,
    });

    JourneyReadinessReport {
        journey_id: journey.id.clone(),
        is_ready: blocking_reasons.is_empty(),
        checks,
        blocking_reasons,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn sample_journey() -> Journey {
        Journey {
            id: "j-1".to_string(),
            label: "Home trip".to_string(),
            train_number: "12301".to_string(),
            train_name: "Howrah Rajdhani".to_string(),
            from: "HWH".to_string(),
            to: "NDLS".to_string(),
            journey_date: "2026-12-20".to_string(),
            origin_departure_date: Some("2026-12-20".to_string()),
            origin_departure_time: Some("16:55".to_string()),
            boarding_station: None,
            boarding_date: None,
            origin_date_confirmed: true,
            route_confirmed: true,
            travel_class: TravelClass::ThirdAc,
            passengers: vec![Passenger {
                id: "p-1".to_string(),
                name: "Aarav Sharma".to_string(),
                age: 29,
                gender: Gender::Male,
                berth: "Lower".to_string(),
            }],
            automatic_mode: true,
            lead_time_minutes: 10,
            created_at: 1700000000000,
        }
    }

    #[test]
    fn validates_valid_journey() {
        let j = sample_journey();
        assert_eq!(validate_journey(&j), Ok(()));
    }

    #[test]
    fn rejects_invalid_train_number() {
        let mut j = sample_journey();
        j.train_number = "12A45".to_string();
        assert_eq!(validate_journey(&j), Err(JourneyError::InvalidTrainNumber));
    }

    #[test]
    fn rejects_same_stations() {
        let mut j = sample_journey();
        j.to = "hwh".to_string();
        assert_eq!(validate_journey(&j), Err(JourneyError::SameStations));
    }

    #[test]
    fn rejects_invalid_dates_and_times() {
        let mut j = sample_journey();
        j.journey_date = "20-12-2026".to_string();
        assert_eq!(validate_journey(&j), Err(JourneyError::InvalidJourneyDate));

        let mut j2 = sample_journey();
        j2.origin_departure_date = Some("not-a-date".to_string());
        assert_eq!(validate_journey(&j2), Err(JourneyError::InvalidOriginDate));

        let mut j3 = sample_journey();
        j3.origin_departure_time = Some("25:99".to_string());
        assert_eq!(validate_journey(&j3), Err(JourneyError::InvalidOriginTime));
    }

    #[test]
    fn rejects_invalid_passenger_and_lead_time() {
        let mut j = sample_journey();
        j.passengers[0].name = "   ".to_string();
        assert_eq!(
            validate_journey(&j),
            Err(JourneyError::InvalidPassengerName { index: 1 })
        );

        let mut j2 = sample_journey();
        j2.passengers[0].age = 0;
        assert_eq!(
            validate_journey(&j2),
            Err(JourneyError::InvalidPassengerAge { index: 1 })
        );

        let mut j3 = sample_journey();
        j3.lead_time_minutes = 121;
        assert_eq!(validate_journey(&j3), Err(JourneyError::InvalidLeadTime));
    }

    #[test]
    fn enforces_max_four_passengers_for_tatkal_pnr() {
        let mut j = sample_journey();
        for idx in 2..=4 {
            j.passengers.push(Passenger {
                id: format!("p-{idx}"),
                name: format!("Passenger {idx}"),
                age: 25,
                gender: Gender::Female,
                berth: "No preference".to_string(),
            });
        }
        assert_eq!(validate_journey(&j), Ok(()));

        j.passengers.push(Passenger {
            id: "p-5".to_string(),
            name: "Passenger 5".to_string(),
            age: 25,
            gender: Gender::Male,
            berth: "No preference".to_string(),
        });
        assert_eq!(
            validate_journey(&j),
            Err(JourneyError::TooManyPassengers { count: 5, max: 4 })
        );
    }

    #[test]
    fn validates_boarding_station_and_boarding_date_against_origin() {
        let mut j = sample_journey();
        j.boarding_station = Some("NDLS".to_string());
        assert_eq!(
            validate_journey(&j),
            Err(JourneyError::InvalidBoardingStation)
        );

        let mut j2 = sample_journey();
        j2.origin_departure_date = Some("2026-12-20".to_string());
        j2.boarding_date = Some("2026-12-19".to_string());
        assert_eq!(
            validate_journey(&j2),
            Err(JourneyError::BoardingBeforeOrigin)
        );

        let mut j3 = sample_journey();
        j3.train_number = "123".to_string();
        assert_eq!(validate_journey(&j3), Err(JourneyError::InvalidTrainNumber));
    }

    #[test]
    fn validates_route_sequence_and_rejects_invalid_boarding_or_destination() {
        use crate::train_provider::{ReferenceFixtureProvider, TrainDataProvider};

        let provider = ReferenceFixtureProvider;
        let route = provider
            .lookup_train("12301")
            .expect("lookup")
            .expect("12301 exists");

        // Valid intermediate boarding: PRYJ (stop 5) -> NDLS (stop 7)
        let mut valid = sample_journey();
        valid.from = "HWH".to_string();
        valid.boarding_station = Some("PRYJ".to_string());
        valid.to = "NDLS".to_string();
        let report = validate_journey_against_route(&valid, &route).expect("valid route");
        assert_eq!(report.status, RouteValidationStatus::OfflineReference);
        assert!(report.manual_confirmation_required);
        assert_eq!(report.origin_station, "HWH");
        assert_eq!(report.effective_boarding_station, "PRYJ");
        assert_eq!(report.boarding_day_offset, 1);

        // Stale route never masquerades as fresh or provider-verified
        let mut stale_route = route.clone();
        stale_route.freshness = FreshnessStatus::Stale;
        let stale_report =
            validate_journey_against_route(&valid, &stale_route).expect("stale route");
        assert_eq!(stale_report.status, RouteValidationStatus::StaleCached);
        assert_eq!(stale_report.freshness, FreshnessStatus::Stale);
        assert!(stale_report.manual_confirmation_required);

        // Boarding station not on route
        let mut bad_boarding = sample_journey();
        bad_boarding.boarding_station = Some("KOTA".to_string());
        assert!(matches!(
            validate_journey_against_route(&bad_boarding, &route),
            Err(JourneyError::BoardingNotOnRoute { .. })
        ));

        // Destination not on route
        let mut bad_dest = sample_journey();
        bad_dest.to = "PUNE".to_string();
        assert!(matches!(
            validate_journey_against_route(&bad_dest, &route),
            Err(JourneyError::DestinationNotOnRoute { .. })
        ));

        // Boarding after destination (CNB stop 6 -> DHN stop 2)
        let mut reversed = sample_journey();
        reversed.from = "HWH".to_string();
        reversed.boarding_station = Some("CNB".to_string());
        reversed.to = "DHN".to_string();
        assert!(matches!(
            validate_journey_against_route(&reversed, &route),
            Err(JourneyError::BoardingAfterDestination { .. })
        ));
    }

    #[test]
    fn evaluates_journey_readiness_with_clear_blockers_and_no_pii() {
        let ready = sample_journey();
        let report = evaluate_journey_readiness(&ready);
        assert!(report.is_ready);
        assert!(report.blocking_reasons.is_empty());

        // Manual-mode journey with 4 readiness blockers: passengers, tatkalClass, originDate, routeConfirmed
        let mut not_ready_manual = sample_journey();
        not_ready_manual.automatic_mode = false;
        not_ready_manual.passengers.clear();
        not_ready_manual.origin_date_confirmed = false;
        not_ready_manual.route_confirmed = false;
        not_ready_manual.travel_class = TravelClass::FirstAc;
        let blocked_manual = evaluate_journey_readiness(&not_ready_manual);
        assert!(!blocked_manual.is_ready);
        assert_eq!(blocked_manual.blocking_reasons.len(), 4);
        let failed_keys: Vec<&str> = blocked_manual
            .checks
            .iter()
            .filter(|c| !c.passed)
            .map(|c| c.key.as_str())
            .collect();
        assert_eq!(
            failed_keys,
            vec!["passengers", "tatkalClass", "originDate", "routeConfirmed"]
        );

        // Automatic-mode journey with 1A also fails base validate_journey (journeyFields) -> 5 blockers
        let mut not_ready_auto = not_ready_manual;
        not_ready_auto.automatic_mode = true;
        let blocked_auto = evaluate_journey_readiness(&not_ready_auto);
        assert!(!blocked_auto.is_ready);
        assert_eq!(blocked_auto.blocking_reasons.len(), 5);

        // Verify passenger PII never appears in readiness report strings
        let joined = format!(
            "{} {}",
            blocked_manual.blocking_reasons.join(" "),
            blocked_auto.blocking_reasons.join(" ")
        );
        assert!(!joined.contains("Aarav Sharma"));
    }
}
