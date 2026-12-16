use chrono::{NaiveDate, NaiveTime};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TravelClass {
    #[serde(rename = "1A")]
    FirstAc,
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

impl TravelClass {
    pub fn is_ac(self) -> bool {
        matches!(
            self,
            TravelClass::FirstAc
                | TravelClass::SecondAc
                | TravelClass::ThirdAc
                | TravelClass::ThirdAcEconomy
                | TravelClass::ChairCar
        )
    }

    pub fn code(self) -> &'static str {
        match self {
            TravelClass::FirstAc => "1A",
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
    #[error("Train number must be 1 to 5 digits.")]
    InvalidTrainNumber,
    #[error("Train name is required.")]
    MissingTrainName,
    #[error("From and To stations are required.")]
    MissingStation,
    #[error("From and To stations must be different.")]
    SameStations,
    #[error("Journey date must be a valid YYYY-MM-DD date.")]
    InvalidJourneyDate,
    #[error("Originating departure date must be a valid YYYY-MM-DD date.")]
    InvalidOriginDate,
    #[error("Originating departure time must be in HH:MM 24-hour format.")]
    InvalidOriginTime,
    #[error("Boarding date must be a valid YYYY-MM-DD date.")]
    InvalidBoardingDate,
    #[error("Lead time must be between 0 and 120 minutes.")]
    InvalidLeadTime,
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
    if train_num.is_empty() || train_num.len() > 5 || !train_num.chars().all(|c| c.is_ascii_digit())
    {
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
    NaiveDate::parse_from_str(journey.journey_date.trim(), "%Y-%m-%d")
        .map_err(|_| JourneyError::InvalidJourneyDate)?;

    parse_optional_date(&journey.origin_departure_date)
        .map_err(|_| JourneyError::InvalidOriginDate)?;
    parse_optional_time(&journey.origin_departure_time)
        .map_err(|_| JourneyError::InvalidOriginTime)?;
    parse_optional_date(&journey.boarding_date).map_err(|_| JourneyError::InvalidBoardingDate)?;

    if journey.lead_time_minutes > 120 {
        return Err(JourneyError::InvalidLeadTime);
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
}
