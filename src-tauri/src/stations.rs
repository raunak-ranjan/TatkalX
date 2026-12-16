use std::collections::HashSet;

use serde::{Deserialize, Serialize};

pub const STATION_DATASET_SOURCE: &str =
    "TatkalX Curated Offline Reference Station List (No external dataset imported)";
pub const STATION_DATASET_LICENSE: &str =
    "Unverified internal reference data — confirm station codes against official IRCTC";
pub const STATION_DATASET_VERSION: &str = "2026.2-ref";
pub const STATION_DATASET_UPDATED_IST: &str = "2026-12-16T09:00:00+05:30";

const EMBEDDED_STATIONS_JSON: &str = include_str!("../data/stations.json");

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StationRecord {
    pub code: String,
    pub name: String,
    pub city: String,
    pub state: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub source: String,
    pub dataset_version: String,
    #[serde(default)]
    pub updated_at_ist: String,
    pub verified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DatasetProvenance {
    pub source: String,
    pub license: String,
    pub version: String,
    pub updated_at_ist: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StationSearchResponse {
    pub query: String,
    pub results: Vec<StationRecord>,
    pub provenance: DatasetProvenance,
}

#[derive(Debug, Deserialize)]
struct RawStationEntry {
    code: String,
    name: String,
    city: String,
    state: String,
    #[serde(default)]
    aliases: Vec<String>,
}

pub fn station_dataset_provenance() -> DatasetProvenance {
    DatasetProvenance {
        source: STATION_DATASET_SOURCE.to_string(),
        license: STATION_DATASET_LICENSE.to_string(),
        version: STATION_DATASET_VERSION.to_string(),
        updated_at_ist: STATION_DATASET_UPDATED_IST.to_string(),
    }
}

/// Loads the embedded station dataset, normalizing codes to uppercase and
/// deduplicating by station code so duplicate entries cannot leak into search or DB.
pub fn load_embedded_stations() -> Result<Vec<StationRecord>, serde_json::Error> {
    let raw: Vec<RawStationEntry> = serde_json::from_str(EMBEDDED_STATIONS_JSON)?;
    Ok(dedupe_stations(raw))
}

pub fn dedupe_stations_from_raw(
    entries: impl IntoIterator<Item = (String, String, String, String)>,
) -> Vec<StationRecord> {
    let raw = entries
        .into_iter()
        .map(|(code, name, city, state)| RawStationEntry {
            code,
            name,
            city,
            state,
            aliases: Vec::new(),
        });
    dedupe_stations(raw)
}

fn dedupe_stations(raw: impl IntoIterator<Item = RawStationEntry>) -> Vec<StationRecord> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for entry in raw {
        let code = entry.code.trim().to_uppercase();
        if code.is_empty() || !seen.insert(code.clone()) {
            continue;
        }
        let aliases = entry
            .aliases
            .into_iter()
            .map(|a| a.trim().to_string())
            .filter(|a| !a.is_empty())
            .collect();
        out.push(StationRecord {
            code,
            name: entry.name.trim().to_string(),
            city: entry.city.trim().to_string(),
            state: entry.state.trim().to_string(),
            aliases,
            source: STATION_DATASET_SOURCE.to_string(),
            dataset_version: STATION_DATASET_VERSION.to_string(),
            updated_at_ist: STATION_DATASET_UPDATED_IST.to_string(),
            verified: false,
        });
    }
    out
}

pub fn search_in_memory(
    stations: &[StationRecord],
    query: &str,
    limit: usize,
) -> Vec<StationRecord> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return stations.iter().take(limit).cloned().collect();
    }

    let mut ranked: Vec<(u8, &StationRecord)> = Vec::new();
    let mut seen_codes = HashSet::new();

    for st in stations {
        if !seen_codes.insert(st.code.as_str()) {
            continue;
        }
        let code_l = st.code.to_lowercase();
        let name_l = st.name.to_lowercase();
        let city_l = st.city.to_lowercase();
        let alias_match = st.aliases.iter().any(|a| a.to_lowercase().contains(&q));
        let alias_exact = st.aliases.iter().any(|a| a.to_lowercase() == q);

        let rank = if code_l == q {
            0
        } else if code_l.starts_with(&q) || alias_exact {
            1
        } else if name_l.starts_with(&q) {
            2
        } else if name_l.contains(&q) || city_l.contains(&q) || code_l.contains(&q) || alias_match {
            3
        } else {
            continue;
        };
        ranked.push((rank, st));
    }

    ranked.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.code.cmp(&b.1.code)));
    ranked
        .into_iter()
        .take(limit)
        .map(|(_, st)| st.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_embedded_stations_without_duplicates() {
        let stations = load_embedded_stations().expect("embedded stations JSON");
        assert_eq!(stations.len(), 60);
        let codes: HashSet<&str> = stations.iter().map(|s| s.code.as_str()).collect();
        assert_eq!(codes.len(), stations.len());
    }

    #[test]
    fn searches_by_code_name_city_and_alias_case_insensitively() {
        let stations = load_embedded_stations().expect("embedded stations");
        let by_code = search_in_memory(&stations, "hwh", 5);
        assert_eq!(by_code.first().map(|s| s.code.as_str()), Some("HWH"));

        let by_name = search_in_memory(&stations, "howrah", 5);
        assert_eq!(by_name.first().map(|s| s.code.as_str()), Some("HWH"));

        let by_alias = search_in_memory(&stations, "allahabad", 5);
        assert_eq!(by_alias.first().map(|s| s.code.as_str()), Some("PRYJ"));

        let by_old_code = search_in_memory(&stations, "mgs", 5);
        assert_eq!(by_old_code.first().map(|s| s.code.as_str()), Some("DDU"));
    }

    #[test]
    fn handles_unknown_and_duplicate_stations() {
        let deduped = dedupe_stations_from_raw([
            (
                "ndls".to_string(),
                "New Delhi".to_string(),
                "New Delhi".to_string(),
                "Delhi".to_string(),
            ),
            (
                "NDLS".to_string(),
                "New Delhi Duplicate".to_string(),
                "New Delhi".to_string(),
                "Delhi".to_string(),
            ),
        ]);
        assert_eq!(deduped.len(), 1);
        assert_eq!(deduped[0].code, "NDLS");
        assert!(!deduped[0].verified);

        let unknown = search_in_memory(&deduped, "ZZZZZ", 5);
        assert!(unknown.is_empty());
    }
}
