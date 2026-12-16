use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use chrono_tz::Asia::Kolkata;
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::journey::{parse_optional_date, validate_journey, Journey, JourneyError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScheduleStatus {
    Disabled,
    Scheduled,
    Preparing,
    BrowserReady,
    ActionNeeded,
    Completed,
    Missed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CalculationPrecision {
    Confirmed,
    Estimated,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpeningCalculation {
    pub source_date: String,
    pub used_origin_date: bool,
    pub precision: CalculationPrecision,
    pub opening_time_ist: String,
    pub trigger_time_ist: String,
    pub opening_timestamp_ms: i64,
    pub trigger_timestamp_ms: i64,
    pub lead_time_minutes: u32,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleJob {
    pub id: String,
    pub journey_id: String,
    pub idempotency_key: String,
    pub status: ScheduleStatus,
    pub opening_time_ist: String,
    pub trigger_time_ist: String,
    pub opening_timestamp_ms: i64,
    pub trigger_timestamp_ms: i64,
    pub source_date: String,
    pub precision: CalculationPrecision,
    pub calculation_note: String,
    pub lead_time_minutes: u32,
    pub last_error: Option<String>,
    pub triggered_at: Option<String>,
    pub updated_at: i64,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ScheduleError {
    #[error("Invalid journey: {0}")]
    InvalidJourney(#[from] JourneyError),
    #[error("Ordinary Tatkal booking is not supported for class {class_code}.")]
    UnsupportedTatkalClass { class_code: String },
    #[error(
        "Confirmed originating-station departure date is required before enabling Automatic Mode."
    )]
    OriginDateConfirmationRequired,
    #[error("Train route must be verified or manually confirmed before enabling Automatic Mode.")]
    RouteConfirmationRequired,
    #[error("Failed to resolve IST date/time for {date} {time}")]
    TimezoneResolutionFailed { date: String, time: String },
    #[error("Date arithmetic overflow")]
    DateOverflow,
}

pub fn ist_now() -> DateTime<Tz> {
    chrono::Utc::now().with_timezone(&Kolkata)
}

pub fn calculate_tatkal_opening(journey: &Journey) -> Result<OpeningCalculation, ScheduleError> {
    validate_journey(journey)?;

    if !journey.travel_class.supports_tatkal() {
        return Err(ScheduleError::UnsupportedTatkalClass {
            class_code: journey.travel_class.code().to_string(),
        });
    }

    let origin_date = parse_optional_date(&journey.origin_departure_date)
        .map_err(|_| JourneyError::InvalidOriginDate)?;
    let journey_date = NaiveDate::parse_from_str(journey.journey_date.trim(), "%Y-%m-%d")
        .map_err(|_| JourneyError::InvalidJourneyDate)?;

    let (base_date, used_origin_date) = match origin_date {
        Some(d) => (d, true),
        None => (journey_date, false),
    };

    let precision = if used_origin_date && journey.origin_date_confirmed {
        CalculationPrecision::Confirmed
    } else {
        CalculationPrecision::Estimated
    };

    let opening_date = base_date.pred_opt().ok_or(ScheduleError::DateOverflow)?;

    let opening_hour = if journey.travel_class.is_ac() { 10 } else { 11 };
    let opening_naive_time =
        NaiveTime::from_hms_opt(opening_hour, 0, 0).ok_or(ScheduleError::DateOverflow)?;
    let opening_naive_dt = NaiveDateTime::new(opening_date, opening_naive_time);

    let opening_ist = Kolkata
        .from_local_datetime(&opening_naive_dt)
        .single()
        .ok_or_else(|| ScheduleError::TimezoneResolutionFailed {
            date: opening_date.format("%Y-%m-%d").to_string(),
            time: format!("{opening_hour:02}:00:00"),
        })?;

    let trigger_ist = opening_ist - Duration::minutes(i64::from(journey.lead_time_minutes));

    let note = match precision {
        CalculationPrecision::Confirmed => format!(
            "Confirmed using train originating departure date {} (IST).",
            base_date.format("%Y-%m-%d")
        ),
        CalculationPrecision::Estimated => {
            if used_origin_date {
                format!(
                    "Estimated from originating date {}; please confirm train schedule.",
                    base_date.format("%Y-%m-%d")
                )
            } else {
                format!(
                    "Estimated from journey date {} (no originating departure date set); verify if train starts a day earlier.",
                    base_date.format("%Y-%m-%d")
                )
            }
        }
    };

    Ok(OpeningCalculation {
        source_date: base_date.format("%Y-%m-%d").to_string(),
        used_origin_date,
        precision,
        opening_time_ist: opening_ist.to_rfc3339(),
        trigger_time_ist: trigger_ist.to_rfc3339(),
        opening_timestamp_ms: opening_ist.timestamp_millis(),
        trigger_timestamp_ms: trigger_ist.timestamp_millis(),
        lead_time_minutes: journey.lead_time_minutes,
        note,
    })
}

pub fn build_schedule_job(
    journey: &Journey,
    now_ist: DateTime<Tz>,
) -> Result<ScheduleJob, ScheduleError> {
    validate_journey(journey)?;
    let now_ms = now_ist.timestamp_millis();

    if !journey.automatic_mode && !journey.travel_class.supports_tatkal() {
        return Ok(ScheduleJob {
            id: format!("job-{}", journey.id),
            journey_id: journey.id.clone(),
            idempotency_key: format!("{}:unsupported", journey.id),
            status: ScheduleStatus::Disabled,
            opening_time_ist: String::new(),
            trigger_time_ist: String::new(),
            opening_timestamp_ms: 0,
            trigger_timestamp_ms: 0,
            source_date: journey.origin_departure_date.clone().unwrap_or_default(),
            precision: CalculationPrecision::Estimated,
            calculation_note: format!(
                "Ordinary Tatkal scheduling is not supported for class {}.",
                journey.travel_class.code()
            ),
            lead_time_minutes: journey.lead_time_minutes,
            last_error: None,
            triggered_at: None,
            updated_at: now_ms,
        });
    }

    let calc = calculate_tatkal_opening(journey)?;
    if journey.automatic_mode && calc.precision != CalculationPrecision::Confirmed {
        return Err(ScheduleError::OriginDateConfirmationRequired);
    }
    if journey.automatic_mode && !journey.route_confirmed {
        return Err(ScheduleError::RouteConfirmationRequired);
    }

    let status = if !journey.automatic_mode {
        ScheduleStatus::Disabled
    } else if now_ms > calc.opening_timestamp_ms {
        ScheduleStatus::Missed
    } else {
        ScheduleStatus::Scheduled
    };

    let last_error = if status == ScheduleStatus::Missed {
        Some("Tatkal opening window already passed before scheduling.".to_string())
    } else {
        None
    };

    let idempotency_key = format!("{}:{}", journey.id, calc.opening_time_ist);

    Ok(ScheduleJob {
        id: format!("job-{}", journey.id),
        journey_id: journey.id.clone(),
        idempotency_key,
        status,
        opening_time_ist: calc.opening_time_ist,
        trigger_time_ist: calc.trigger_time_ist,
        opening_timestamp_ms: calc.opening_timestamp_ms,
        trigger_timestamp_ms: calc.trigger_timestamp_ms,
        source_date: calc.source_date,
        precision: calc.precision,
        calculation_note: calc.note,
        lead_time_minutes: calc.lead_time_minutes,
        last_error,
        triggered_at: None,
        updated_at: now_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journey::{Gender, Passenger, TravelClass};

    fn base_journey(class: TravelClass) -> Journey {
        Journey {
            id: "j-test".to_string(),
            label: "Test".to_string(),
            train_number: "12301".to_string(),
            train_name: "Rajdhani".to_string(),
            from: "HWH".to_string(),
            to: "NDLS".to_string(),
            journey_date: "2026-12-20".to_string(),
            origin_departure_date: None,
            origin_departure_time: None,
            boarding_station: None,
            boarding_date: None,
            origin_date_confirmed: false,
            route_confirmed: true,
            travel_class: class,
            passengers: vec![Passenger {
                id: "p1".to_string(),
                name: "Test User".to_string(),
                age: 25,
                gender: Gender::Male,
                berth: "No preference".to_string(),
            }],
            automatic_mode: true,
            lead_time_minutes: 10,
            created_at: 1700000000000,
        }
    }

    #[test]
    fn ac_class_opens_at_10_am_ist_previous_day() {
        let j = base_journey(TravelClass::ThirdAc);
        let calc = calculate_tatkal_opening(&j).expect("calculation should succeed");
        assert_eq!(calc.opening_time_ist, "2026-12-19T10:00:00+05:30");
        assert_eq!(calc.trigger_time_ist, "2026-12-19T09:50:00+05:30");
        assert_eq!(calc.precision, CalculationPrecision::Estimated);
        assert!(!calc.used_origin_date);
    }

    #[test]
    fn non_ac_class_opens_at_11_am_ist_previous_day() {
        let mut j = base_journey(TravelClass::Sleeper);
        j.lead_time_minutes = 15;
        let calc = calculate_tatkal_opening(&j).expect("calculation should succeed");
        assert_eq!(calc.opening_time_ist, "2026-12-19T11:00:00+05:30");
        assert_eq!(calc.trigger_time_ist, "2026-12-19T10:45:00+05:30");

        let j2 = base_journey(TravelClass::SecondSitting);
        let calc2 = calculate_tatkal_opening(&j2).expect("calculation should succeed");
        assert_eq!(calc2.opening_time_ist, "2026-12-19T11:00:00+05:30");
    }

    #[test]
    fn origin_departure_date_overrides_journey_date_and_confirms() {
        let mut j = base_journey(TravelClass::SecondAc);
        j.journey_date = "2026-12-21".to_string(); // boarding after midnight
        j.origin_departure_date = Some("2026-12-20".to_string());
        j.origin_date_confirmed = true;

        let calc = calculate_tatkal_opening(&j).expect("calculation should succeed");
        assert_eq!(calc.source_date, "2026-12-20");
        assert!(calc.used_origin_date);
        assert_eq!(calc.precision, CalculationPrecision::Confirmed);
        assert_eq!(calc.opening_time_ist, "2026-12-19T10:00:00+05:30");
    }

    #[test]
    fn handles_month_and_year_boundary_in_ist() {
        let mut j = base_journey(TravelClass::SecondAc);
        j.journey_date = "2027-01-01".to_string();
        j.origin_departure_date = Some("2027-01-01".to_string());
        j.origin_date_confirmed = true;

        let calc = calculate_tatkal_opening(&j).expect("calculation should succeed");
        assert_eq!(calc.opening_time_ist, "2026-12-31T10:00:00+05:30");

        let mut j_month = base_journey(TravelClass::ThirdAc);
        j_month.journey_date = "2026-05-01".to_string();
        j_month.origin_departure_date = Some("2026-05-01".to_string());
        j_month.origin_date_confirmed = true;
        let calc_month = calculate_tatkal_opening(&j_month).expect("month boundary");
        assert_eq!(calc_month.opening_time_ist, "2026-04-30T10:00:00+05:30");
    }

    #[test]
    fn handles_leap_year_boundary_in_ist() {
        let mut j = base_journey(TravelClass::ThirdAcEconomy);
        j.journey_date = "2028-03-01".to_string();
        j.origin_departure_date = Some("2028-03-01".to_string());
        j.origin_date_confirmed = true;

        let calc = calculate_tatkal_opening(&j).expect("leap year calculation");
        assert_eq!(calc.opening_time_ist, "2028-02-29T10:00:00+05:30");
    }

    #[test]
    fn intermediate_boarding_uses_origin_departure_date_not_boarding_date() {
        let mut j = base_journey(TravelClass::ThirdAc);
        j.from = "HWH".to_string();
        j.to = "NDLS".to_string();
        j.boarding_station = Some("MGS".to_string());
        j.origin_departure_date = Some("2026-12-20".to_string());
        j.boarding_date = Some("2026-12-21".to_string());
        j.journey_date = "2026-12-21".to_string();
        j.origin_date_confirmed = true;

        let calc = calculate_tatkal_opening(&j).expect("intermediate boarding calc");
        assert_eq!(calc.source_date, "2026-12-20");
        assert_eq!(calc.opening_time_ist, "2026-12-19T10:00:00+05:30");
        assert_eq!(calc.precision, CalculationPrecision::Confirmed);
    }

    #[test]
    fn rejects_1a_and_ec_ordinary_tatkal_scheduling() {
        for (class, code) in [
            (TravelClass::FirstAc, "1A"),
            (TravelClass::ExecutiveClass, "EC"),
        ] {
            let j_auto = base_journey(class);
            assert_eq!(
                calculate_tatkal_opening(&j_auto),
                Err(ScheduleError::InvalidJourney(
                    JourneyError::UnsupportedTatkalClass {
                        class_code: code.to_string()
                    }
                ))
            );

            let mut j_manual = base_journey(class);
            j_manual.automatic_mode = false;
            assert_eq!(
                calculate_tatkal_opening(&j_manual),
                Err(ScheduleError::UnsupportedTatkalClass {
                    class_code: code.to_string()
                })
            );
            let manual_job = build_schedule_job(&j_manual, ist_now()).expect("manual job allowed");
            assert_eq!(manual_job.status, ScheduleStatus::Disabled);
        }
    }

    #[test]
    fn validates_all_supported_ac_and_non_ac_tatkal_classes() {
        for class in [
            TravelClass::SecondAc,
            TravelClass::ThirdAc,
            TravelClass::ThirdAcEconomy,
            TravelClass::ChairCar,
        ] {
            let calc = calculate_tatkal_opening(&base_journey(class)).expect("AC class");
            assert_eq!(calc.opening_time_ist, "2026-12-19T10:00:00+05:30");
        }
        for class in [
            TravelClass::Sleeper,
            TravelClass::FirstClass,
            TravelClass::SecondSitting,
        ] {
            let calc = calculate_tatkal_opening(&base_journey(class)).expect("Non-AC class");
            assert_eq!(calc.opening_time_ist, "2026-12-19T11:00:00+05:30");
        }
    }

    #[test]
    fn ist_calculation_is_unaffected_by_us_or_eu_dst_dates() {
        // 2026-03-08 (US DST spring-forward) and 2026-11-01 (US DST fall-back)
        for (origin, expected_opening, expected_utc) in [
            (
                "2026-03-09",
                "2026-03-08T10:00:00+05:30",
                "2026-03-08T04:30:00Z",
            ),
            (
                "2026-11-02",
                "2026-11-01T10:00:00+05:30",
                "2026-11-01T04:30:00Z",
            ),
        ] {
            let mut j = base_journey(TravelClass::ThirdAc);
            j.origin_departure_date = Some(origin.to_string());
            j.origin_date_confirmed = true;
            let calc = calculate_tatkal_opening(&j).expect("dst-independent IST");
            assert_eq!(calc.opening_time_ist, expected_opening);
            let utc_ms = chrono::DateTime::parse_from_rfc3339(expected_utc)
                .expect("valid utc")
                .timestamp_millis();
            assert_eq!(calc.opening_timestamp_ms, utc_ms);
        }
    }

    #[test]
    fn missing_or_unconfirmed_origin_date_cannot_arm_automatic_mode() {
        let mut missing = base_journey(TravelClass::ThirdAc);
        missing.origin_departure_date = None;
        missing.origin_date_confirmed = false;
        missing.automatic_mode = true;
        let calc = calculate_tatkal_opening(&missing).expect("estimate allowed");
        assert_eq!(calc.precision, CalculationPrecision::Estimated);
        assert_eq!(
            build_schedule_job(&missing, ist_now()),
            Err(ScheduleError::OriginDateConfirmationRequired)
        );

        let mut unconfirmed = base_journey(TravelClass::ThirdAc);
        unconfirmed.origin_departure_date = Some("2026-12-20".to_string());
        unconfirmed.origin_date_confirmed = false;
        unconfirmed.automatic_mode = true;
        assert_eq!(
            build_schedule_job(&unconfirmed, ist_now()),
            Err(ScheduleError::OriginDateConfirmationRequired)
        );

        let mut unconfirmed_route = base_journey(TravelClass::ThirdAc);
        unconfirmed_route.origin_departure_date = Some("2026-12-20".to_string());
        unconfirmed_route.origin_date_confirmed = true;
        unconfirmed_route.route_confirmed = false;
        unconfirmed_route.automatic_mode = true;
        assert_eq!(
            build_schedule_job(&unconfirmed_route, ist_now()),
            Err(ScheduleError::RouteConfirmationRequired)
        );
    }

    #[test]
    fn utc_conversion_matches_ist_offset() {
        let j = base_journey(TravelClass::ChairCar);
        let calc = calculate_tatkal_opening(&j).expect("calculation should succeed");
        // 2026-12-19 10:00:00 +05:30 == 2026-12-19 04:30:00 UTC
        let expected_utc = chrono::DateTime::parse_from_rfc3339("2026-12-19T04:30:00Z")
            .expect("valid rfc3339")
            .timestamp_millis();
        assert_eq!(calc.opening_timestamp_ms, expected_utc);
    }
}
