use std::path::Path;
use std::sync::{Arc, Mutex};

use rusqlite::{params, Connection, OptionalExtension};
use thiserror::Error;

use crate::activity_log::{ActivityEntry, ActivityLevel};
use crate::journey::{validate_journey, Journey, JourneyError, Passenger, TravelClass};
use crate::schedule::{CalculationPrecision, ScheduleJob, ScheduleStatus};
use crate::secure_store::{protect_string, unprotect_string, SecureStoreError};

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("Database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("Serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Secure store error: {0}")]
    SecureStore(#[from] SecureStoreError),
    #[error("Journey validation error: {0}")]
    Journey(#[from] JourneyError),
    #[error("Storage lock poisoned")]
    LockPoisoned,
}

#[derive(Clone)]
pub struct Storage {
    conn: Arc<Mutex<Connection>>,
}

impl Storage {
    pub fn open(path: &Path) -> Result<Self, StorageError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        let conn = Connection::open(path)?;
        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        store.migrate()?;
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Self, StorageError> {
        let conn = Connection::open_in_memory()?;
        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&self) -> Result<(), StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        conn.execute_batch(
            "
            PRAGMA foreign_keys = ON;
            PRAGMA journal_mode = WAL;

            CREATE TABLE IF NOT EXISTS journeys (
                id TEXT PRIMARY KEY,
                label TEXT NOT NULL,
                train_number TEXT NOT NULL,
                train_name TEXT NOT NULL,
                from_station TEXT NOT NULL,
                to_station TEXT NOT NULL,
                journey_date TEXT NOT NULL,
                origin_departure_date TEXT,
                origin_departure_time TEXT,
                boarding_station TEXT,
                boarding_date TEXT,
                origin_date_confirmed INTEGER NOT NULL DEFAULT 0,
                travel_class TEXT NOT NULL,
                passengers_protected TEXT NOT NULL,
                automatic_mode INTEGER NOT NULL DEFAULT 0,
                lead_time_minutes INTEGER NOT NULL DEFAULT 10,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS schedule_jobs (
                id TEXT PRIMARY KEY,
                journey_id TEXT NOT NULL UNIQUE,
                idempotency_key TEXT NOT NULL,
                status TEXT NOT NULL,
                opening_time_ist TEXT NOT NULL,
                trigger_time_ist TEXT NOT NULL,
                opening_timestamp_ms INTEGER NOT NULL,
                trigger_timestamp_ms INTEGER NOT NULL,
                source_date TEXT NOT NULL,
                precision TEXT NOT NULL,
                calculation_note TEXT NOT NULL,
                lead_time_minutes INTEGER NOT NULL,
                last_error TEXT,
                triggered_at TEXT,
                updated_at INTEGER NOT NULL,
                FOREIGN KEY(journey_id) REFERENCES journeys(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS app_settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS activity_log (
                id TEXT PRIMARY KEY,
                timestamp_ist TEXT NOT NULL,
                timestamp_ms INTEGER NOT NULL,
                journey_id TEXT,
                job_id TEXT,
                level TEXT NOT NULL,
                action TEXT NOT NULL,
                message TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_activity_log_ts ON activity_log(timestamp_ms DESC);
            ",
        )?;
        Ok(())
    }

    pub fn upsert_journey(&self, journey: &Journey) -> Result<(), StorageError> {
        let (passengers_protected, travel_class_json) = Self::prepare_journey_payload(journey)?;
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        Self::upsert_journey_on_conn(&conn, journey, &passengers_protected, &travel_class_json)
    }

    pub fn upsert_journey_and_schedule_tx(
        &self,
        journey: &Journey,
        job: &ScheduleJob,
    ) -> Result<(), StorageError> {
        // Validate and encrypt before opening the SQLite transaction.
        let (passengers_protected, travel_class_json) = Self::prepare_journey_payload(journey)?;
        let status_str = serde_json::to_string(&job.status)?;
        let precision_str = serde_json::to_string(&job.precision)?;

        let mut conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        let tx = conn.transaction()?;
        Self::upsert_journey_on_conn(&tx, journey, &passengers_protected, &travel_class_json)?;
        Self::upsert_schedule_job_on_conn(&tx, job, &status_str, &precision_str)?;
        tx.commit()?;
        Ok(())
    }

    fn prepare_journey_payload(journey: &Journey) -> Result<(String, String), StorageError> {
        validate_journey(journey)?;
        let passengers_json = serde_json::to_string(&journey.passengers)?;
        let passengers_protected = protect_string(&passengers_json)?;
        let travel_class_json = serde_json::to_string(&journey.travel_class)?;
        Ok((passengers_protected, travel_class_json))
    }

    fn upsert_journey_on_conn(
        conn: &Connection,
        journey: &Journey,
        passengers_protected: &str,
        travel_class_json: &str,
    ) -> Result<(), StorageError> {
        conn.execute(
            "
            INSERT INTO journeys (
                id, label, train_number, train_name, from_station, to_station,
                journey_date, origin_departure_date, origin_departure_time,
                boarding_station, boarding_date, origin_date_confirmed,
                travel_class, passengers_protected, automatic_mode, lead_time_minutes, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
            ON CONFLICT(id) DO UPDATE SET
                label = excluded.label,
                train_number = excluded.train_number,
                train_name = excluded.train_name,
                from_station = excluded.from_station,
                to_station = excluded.to_station,
                journey_date = excluded.journey_date,
                origin_departure_date = excluded.origin_departure_date,
                origin_departure_time = excluded.origin_departure_time,
                boarding_station = excluded.boarding_station,
                boarding_date = excluded.boarding_date,
                origin_date_confirmed = excluded.origin_date_confirmed,
                travel_class = excluded.travel_class,
                passengers_protected = excluded.passengers_protected,
                automatic_mode = excluded.automatic_mode,
                lead_time_minutes = excluded.lead_time_minutes
            ",
            params![
                journey.id,
                journey.label,
                journey.train_number,
                journey.train_name,
                journey.from,
                journey.to,
                journey.journey_date,
                journey.origin_departure_date,
                journey.origin_departure_time,
                journey.boarding_station,
                journey.boarding_date,
                i32::from(journey.origin_date_confirmed),
                travel_class_json,
                passengers_protected,
                i32::from(journey.automatic_mode),
                journey.lead_time_minutes,
                journey.created_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_journeys(&self) -> Result<Vec<Journey>, StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        let mut stmt = conn.prepare(
            "SELECT id, label, train_number, train_name, from_station, to_station,
                    journey_date, origin_departure_date, origin_departure_time,
                    boarding_station, boarding_date, origin_date_confirmed,
                    travel_class, passengers_protected, automatic_mode, lead_time_minutes, created_at
             FROM journeys
             ORDER BY created_at DESC",
        )?;

        let rows = stmt.query_map([], |row| {
            let travel_class_str: String = row.get(12)?;
            let passengers_protected: String = row.get(13)?;
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, Option<String>>(9)?,
                row.get::<_, Option<String>>(10)?,
                row.get::<_, i32>(11)? != 0,
                travel_class_str,
                passengers_protected,
                row.get::<_, i32>(14)? != 0,
                row.get::<_, u32>(15)?,
                row.get::<_, i64>(16)?,
            ))
        })?;

        let mut journeys = Vec::new();
        for row_res in rows {
            let (
                id,
                label,
                train_number,
                train_name,
                from,
                to,
                journey_date,
                origin_departure_date,
                origin_departure_time,
                boarding_station,
                boarding_date,
                origin_date_confirmed,
                travel_class_str,
                passengers_protected,
                automatic_mode,
                lead_time_minutes,
                created_at,
            ) = row_res?;

            let travel_class: TravelClass = serde_json::from_str(&travel_class_str)?;
            let passengers_json = unprotect_string(&passengers_protected)?;
            let passengers: Vec<Passenger> = serde_json::from_str(&passengers_json)?;

            journeys.push(Journey {
                id,
                label,
                train_number,
                train_name,
                from,
                to,
                journey_date,
                origin_departure_date,
                origin_departure_time,
                boarding_station,
                boarding_date,
                origin_date_confirmed,
                travel_class,
                passengers,
                automatic_mode,
                lead_time_minutes,
                created_at,
            });
        }

        Ok(journeys)
    }

    pub fn get_journey(&self, journey_id: &str) -> Result<Option<Journey>, StorageError> {
        let journeys = self.list_journeys()?;
        Ok(journeys.into_iter().find(|j| j.id == journey_id))
    }

    pub fn delete_journey(&self, journey_id: &str) -> Result<bool, StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        let affected = conn.execute("DELETE FROM journeys WHERE id = ?1", params![journey_id])?;
        Ok(affected > 0)
    }

    pub fn upsert_schedule_job(&self, job: &ScheduleJob) -> Result<(), StorageError> {
        let status_str = serde_json::to_string(&job.status)?;
        let precision_str = serde_json::to_string(&job.precision)?;
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        Self::upsert_schedule_job_on_conn(&conn, job, &status_str, &precision_str)
    }

    fn upsert_schedule_job_on_conn(
        conn: &Connection,
        job: &ScheduleJob,
        status_str: &str,
        precision_str: &str,
    ) -> Result<(), StorageError> {
        conn.execute(
            "
            INSERT INTO schedule_jobs (
                id, journey_id, idempotency_key, status, opening_time_ist, trigger_time_ist,
                opening_timestamp_ms, trigger_timestamp_ms, source_date, precision,
                calculation_note, lead_time_minutes, last_error, triggered_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
            ON CONFLICT(journey_id) DO UPDATE SET
                id = excluded.id,
                idempotency_key = excluded.idempotency_key,
                status = excluded.status,
                opening_time_ist = excluded.opening_time_ist,
                trigger_time_ist = excluded.trigger_time_ist,
                opening_timestamp_ms = excluded.opening_timestamp_ms,
                trigger_timestamp_ms = excluded.trigger_timestamp_ms,
                source_date = excluded.source_date,
                precision = excluded.precision,
                calculation_note = excluded.calculation_note,
                lead_time_minutes = excluded.lead_time_minutes,
                last_error = excluded.last_error,
                triggered_at = excluded.triggered_at,
                updated_at = excluded.updated_at
            ",
            params![
                job.id,
                job.journey_id,
                job.idempotency_key,
                status_str,
                job.opening_time_ist,
                job.trigger_time_ist,
                job.opening_timestamp_ms,
                job.trigger_timestamp_ms,
                job.source_date,
                precision_str,
                job.calculation_note,
                job.lead_time_minutes,
                job.last_error,
                job.triggered_at,
                job.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_schedule_jobs(&self) -> Result<Vec<ScheduleJob>, StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        let mut stmt = conn.prepare(
            "SELECT id, journey_id, idempotency_key, status, opening_time_ist, trigger_time_ist,
                    opening_timestamp_ms, trigger_timestamp_ms, source_date, precision,
                    calculation_note, lead_time_minutes, last_error, triggered_at, updated_at
             FROM schedule_jobs
             ORDER BY trigger_timestamp_ms ASC",
        )?;

        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, i64>(7)?,
                row.get::<_, String>(8)?,
                row.get::<_, String>(9)?,
                row.get::<_, String>(10)?,
                row.get::<_, u32>(11)?,
                row.get::<_, Option<String>>(12)?,
                row.get::<_, Option<String>>(13)?,
                row.get::<_, i64>(14)?,
            ))
        })?;

        let mut jobs = Vec::new();
        for row_res in rows {
            let (
                id,
                journey_id,
                idempotency_key,
                status_str,
                opening_time_ist,
                trigger_time_ist,
                opening_timestamp_ms,
                trigger_timestamp_ms,
                source_date,
                precision_str,
                calculation_note,
                lead_time_minutes,
                last_error,
                triggered_at,
                updated_at,
            ) = row_res?;

            let status: ScheduleStatus = serde_json::from_str(&status_str)?;
            let precision: CalculationPrecision = serde_json::from_str(&precision_str)?;

            jobs.push(ScheduleJob {
                id,
                journey_id,
                idempotency_key,
                status,
                opening_time_ist,
                trigger_time_ist,
                opening_timestamp_ms,
                trigger_timestamp_ms,
                source_date,
                precision,
                calculation_note,
                lead_time_minutes,
                last_error,
                triggered_at,
                updated_at,
            });
        }
        Ok(jobs)
    }

    pub fn get_schedule_job(&self, job_id: &str) -> Result<Option<ScheduleJob>, StorageError> {
        let jobs = self.list_schedule_jobs()?;
        Ok(jobs.into_iter().find(|j| j.id == job_id))
    }

    /// Atomically transitions a job from `Scheduled` to `Preparing` if and only if
    /// its status is currently `Scheduled` and `idempotency_key` matches.
    pub fn try_claim_job_for_preparation(
        &self,
        job_id: &str,
        idempotency_key: &str,
        now_ms: i64,
    ) -> Result<bool, StorageError> {
        let scheduled = serde_json::to_string(&ScheduleStatus::Scheduled)?;
        let preparing = serde_json::to_string(&ScheduleStatus::Preparing)?;
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        let affected = conn.execute(
            "UPDATE schedule_jobs
             SET status = ?1, updated_at = ?2
             WHERE id = ?3 AND idempotency_key = ?4 AND status = ?5 AND triggered_at IS NULL",
            params![preparing, now_ms, job_id, idempotency_key, scheduled],
        )?;
        Ok(affected == 1)
    }

    /// Atomically claims a `Missed` or `Failed` job for user-requested late preparation.
    pub fn try_claim_late_preparation(
        &self,
        job_id: &str,
        now_ms: i64,
    ) -> Result<bool, StorageError> {
        let preparing = serde_json::to_string(&ScheduleStatus::Preparing)?;
        let missed = serde_json::to_string(&ScheduleStatus::Missed)?;
        let failed = serde_json::to_string(&ScheduleStatus::Failed)?;
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        let affected = conn.execute(
            "UPDATE schedule_jobs
             SET status = ?1, last_error = NULL, updated_at = ?2
             WHERE id = ?3 AND status IN (?4, ?5)",
            params![preparing, now_ms, job_id, missed, failed],
        )?;
        Ok(affected == 1)
    }

    pub fn update_job_status(
        &self,
        job_id: &str,
        status: ScheduleStatus,
        last_error: Option<String>,
        triggered_at: Option<String>,
        updated_at: i64,
    ) -> Result<bool, StorageError> {
        let status_str = serde_json::to_string(&status)?;
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        let affected = conn.execute(
            "UPDATE schedule_jobs
             SET status = ?1,
                 last_error = ?2,
                 triggered_at = COALESCE(?3, triggered_at),
                 updated_at = ?4
             WHERE id = ?5",
            params![status_str, last_error, triggered_at, updated_at, job_id],
        )?;
        Ok(affected == 1)
    }

    /// Transitions a job out of `Preparing` only if it has not been cancelled
    /// or otherwise modified while preparation actions were running.
    pub fn finish_preparation_if_still_preparing(
        &self,
        job_id: &str,
        status: ScheduleStatus,
        last_error: Option<String>,
        triggered_at: Option<String>,
        updated_at: i64,
    ) -> Result<bool, StorageError> {
        let preparing_str = serde_json::to_string(&ScheduleStatus::Preparing)?;
        let status_str = serde_json::to_string(&status)?;
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        let affected = conn.execute(
            "UPDATE schedule_jobs
             SET status = ?1,
                 last_error = ?2,
                 triggered_at = COALESCE(?3, triggered_at),
                 updated_at = ?4
             WHERE id = ?5 AND status = ?6",
            params![
                status_str,
                last_error,
                triggered_at,
                updated_at,
                job_id,
                preparing_str
            ],
        )?;
        Ok(affected == 1)
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>, StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        let val = conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(val)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        conn.execute(
            "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn insert_activity(&self, entry: &ActivityEntry) -> Result<(), StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        conn.execute(
            "INSERT INTO activity_log (id, timestamp_ist, timestamp_ms, journey_id, job_id, level, action, message)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                entry.id,
                entry.timestamp_ist,
                entry.timestamp_ms,
                entry.journey_id,
                entry.job_id,
                entry.level.as_str(),
                entry.action,
                entry.message,
            ],
        )?;
        Ok(())
    }

    pub fn list_activity(&self, limit: usize) -> Result<Vec<ActivityEntry>, StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        let mut stmt = conn.prepare(
            "SELECT id, timestamp_ist, timestamp_ms, journey_id, job_id, level, action, message
             FROM activity_log
             ORDER BY timestamp_ms DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            let level_str: String = row.get(5)?;
            Ok(ActivityEntry {
                id: row.get(0)?,
                timestamp_ist: row.get(1)?,
                timestamp_ms: row.get(2)?,
                journey_id: row.get(3)?,
                job_id: row.get(4)?,
                level: ActivityLevel::from_str_lossy(&level_str),
                action: row.get(6)?,
                message: row.get(7)?,
            })
        })?;
        let mut items = Vec::new();
        for r in rows {
            items.push(r?);
        }
        Ok(items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journey::{Gender, Passenger};
    use crate::schedule::{build_schedule_job, ist_now};

    fn make_journey() -> Journey {
        Journey {
            id: "j-store-1".to_string(),
            label: "Store Test".to_string(),
            train_number: "12301".to_string(),
            train_name: "Rajdhani Express".to_string(),
            from: "HWH".to_string(),
            to: "NDLS".to_string(),
            journey_date: "2027-02-10".to_string(),
            origin_departure_date: Some("2027-02-10".to_string()),
            origin_departure_time: Some("16:55".to_string()),
            boarding_station: None,
            boarding_date: None,
            origin_date_confirmed: true,
            travel_class: TravelClass::ThirdAc,
            passengers: vec![Passenger {
                id: "p1".to_string(),
                name: "Riya Sen".to_string(),
                age: 26,
                gender: Gender::Female,
                berth: "Side Lower".to_string(),
            }],
            automatic_mode: true,
            lead_time_minutes: 10,
            created_at: 1700000000000,
        }
    }

    #[test]
    fn saves_and_loads_journey_and_job_with_duplicate_claim_prevention() {
        let store = Storage::open_in_memory().expect("in-memory db");
        let journey = make_journey();
        store.upsert_journey(&journey).expect("upsert journey");

        let loaded = store.list_journeys().expect("list journeys");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].passengers[0].name, "Riya Sen");

        let job = build_schedule_job(&journey, ist_now()).expect("build job");
        store.upsert_schedule_job(&job).expect("upsert job");

        // First claim succeeds
        assert!(store
            .try_claim_job_for_preparation(&job.id, &job.idempotency_key, 1700000001000)
            .expect("first claim"));
        // Second claim with same idempotency key MUST fail (duplicate prevention)
        assert!(!store
            .try_claim_job_for_preparation(&job.id, &job.idempotency_key, 1700000002000)
            .expect("second claim"));
    }

    #[test]
    fn file_backed_sqlite_and_dpapi_roundtrip_hides_plaintext() {
        let db_path =
            std::env::temp_dir().join(format!("tatkalx_test_{}.sqlite3", uuid::Uuid::new_v4()));
        let journey = make_journey();
        let job = build_schedule_job(&journey, ist_now()).expect("build job");

        {
            let store = Storage::open(&db_path).expect("open file db");
            store.upsert_journey(&journey).expect("upsert journey");
            store.upsert_schedule_job(&job).expect("upsert job");
        }

        // Verify raw SQLite column does not contain plaintext passenger PII
        {
            let raw_conn = Connection::open(&db_path).expect("raw sqlite open");
            let protected: String = raw_conn
                .query_row(
                    "SELECT passengers_protected FROM journeys WHERE id = ?1",
                    params![journey.id],
                    |row| row.get(0),
                )
                .expect("query raw column");
            assert!(!protected.contains("Riya Sen"));
            #[cfg(windows)]
            assert!(protected.starts_with("dpapi:"));
        }

        // Reopen Storage (simulating restart) and verify full decryption + job recovery
        {
            let reopened = Storage::open(&db_path).expect("reopen file db");
            let journeys = reopened.list_journeys().expect("list journeys");
            assert_eq!(journeys.len(), 1);
            assert_eq!(journeys[0].passengers[0].name, "Riya Sen");
            let jobs = reopened.list_schedule_jobs().expect("list jobs");
            assert_eq!(jobs.len(), 1);
            assert_eq!(jobs[0].idempotency_key, job.idempotency_key);
        }

        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(db_path.with_extension("sqlite3-wal"));
        let _ = std::fs::remove_file(db_path.with_extension("sqlite3-shm"));
    }

    #[test]
    fn atomic_save_rolls_back_journey_when_schedule_write_fails() {
        let store = Storage::open_in_memory().expect("in-memory db");
        let journey = make_journey();
        let job = build_schedule_job(&journey, ist_now()).expect("build job");

        // Deliberately force the second write (to schedule_jobs) to fail.
        {
            let conn = store.conn.lock().expect("lock");
            conn.execute_batch(
                "CREATE TRIGGER fail_schedule_insert
                 BEFORE INSERT ON schedule_jobs
                 BEGIN
                     SELECT RAISE(ABORT, 'simulated schedule_jobs write failure');
                 END;",
            )
            .expect("create trigger");
        }

        let err = store
            .upsert_journey_and_schedule_tx(&journey, &job)
            .unwrap_err();
        assert!(matches!(err, StorageError::Db(_)));

        // Both tables must remain empty: no orphan journey or orphan schedule job.
        assert!(store.list_journeys().expect("list journeys").is_empty());
        assert!(store.list_schedule_jobs().expect("list jobs").is_empty());
    }
}
