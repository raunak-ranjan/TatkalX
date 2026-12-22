use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::backup::Backup;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::Serialize;
use thiserror::Error;

use crate::activity_log::{ActivityEntry, ActivityLevel};
use crate::copilot::PnrRecord;
use crate::journey::{validate_journey, Journey, JourneyError, Passenger, TravelClass};
use crate::native_host::{
    BridgeCommandStatus, FieldVerificationResult, NativeBridgeState, PendingBridgeCommand,
    BRIDGE_COMMAND_TTL_MS,
};
use crate::schedule::{ist_now, CalculationPrecision, ScheduleJob, ScheduleStatus};
use crate::secure_store::{protect_string, unprotect_string, SecureStoreError};
use crate::stations::{load_embedded_stations, search_in_memory, StationRecord};
use crate::train_provider::{
    evaluate_cache_freshness, FreshnessStatus, TrainScheduleInfo, DEFAULT_CACHE_TTL_MINUTES,
};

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
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Backup/restore error: {0}")]
    Backup(String),
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupMetadata {
    pub file_name: String,
    pub path: String,
    pub size_bytes: u64,
    pub schema_version: i64,
    pub journey_count: usize,
    pub job_count: usize,
    pub activity_count: usize,
    pub dpapi_compatible: bool,
    pub unreadable_journeys: usize,
    pub dpapi_warning: Option<String>,
    pub integrity_ok: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupSummary {
    pub path: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub schema_version: i64,
    pub journey_count: usize,
    pub job_count: usize,
    pub activity_count: usize,
    pub created_at_ist: String,
    pub dpapi_note: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreSummary {
    pub restored_from: String,
    pub safety_backup_path: String,
    pub journey_count: usize,
    pub job_count: usize,
    pub activity_count: usize,
    pub dpapi_warning: Option<String>,
}

#[derive(Clone)]
pub struct BridgeStateUpdate<'a> {
    pub connected: bool,
    pub page_state: &'a str,
    pub event_type: &'a str,
    pub timestamp_ist: &'a str,
    pub successful_sync_ist: Option<&'a str>,
    pub summary: Option<&'a str>,
    pub detected_pnr: Option<&'a str>,
    pub field_results: &'a [FieldVerificationResult],
    pub command_id: Option<&'a str>,
    pub command_status: Option<BridgeCommandStatus>,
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
        let mut conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        conn.execute_batch(
            "
            PRAGMA foreign_keys = ON;
            PRAGMA journal_mode = WAL;
            ",
        )?;

        let current_version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let stations = load_embedded_stations()?;

        // Wrap all v1 -> v2 schema DDL, ALTER TABLE, station seeding, and user_version
        // update in a single transaction so any migration failure rolls back cleanly.
        let tx = conn.transaction()?;
        tx.execute_batch(
            "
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
                route_confirmed INTEGER NOT NULL DEFAULT 0,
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
                state_transition TEXT,
                success INTEGER NOT NULL DEFAULT 1,
                message TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_activity_log_ts ON activity_log(timestamp_ms DESC);

            CREATE TABLE IF NOT EXISTS stations (
                code TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                city TEXT NOT NULL,
                state TEXT NOT NULL,
                aliases_json TEXT NOT NULL DEFAULT '[]',
                source TEXT NOT NULL,
                dataset_version TEXT NOT NULL,
                updated_at_ist TEXT NOT NULL DEFAULT '',
                verified INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS train_routes_cache (
                train_number TEXT PRIMARY KEY,
                payload_json TEXT NOT NULL,
                provider_id TEXT NOT NULL DEFAULT '',
                source TEXT NOT NULL,
                retrieved_at_ist TEXT NOT NULL,
                freshness TEXT NOT NULL,
                ttl_minutes INTEGER NOT NULL DEFAULT 1440
            );

            CREATE TABLE IF NOT EXISTS pnr_records (
                id TEXT PRIMARY KEY,
                journey_id TEXT NOT NULL,
                pnr_number TEXT NOT NULL,
                train_number TEXT NOT NULL,
                journey_date TEXT NOT NULL,
                confirmed_by_user INTEGER NOT NULL DEFAULT 1,
                status_note TEXT NOT NULL,
                created_at_ist TEXT NOT NULL,
                FOREIGN KEY(journey_id) REFERENCES journeys(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS bridge_state (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                connected INTEGER NOT NULL DEFAULT 0,
                page_state TEXT NOT NULL DEFAULT 'UnknownPage',
                last_event_type TEXT,
                last_event_ist TEXT,
                last_successful_sync_ist TEXT,
                last_summary TEXT,
                detected_pnr TEXT,
                field_results_json TEXT NOT NULL DEFAULT '[]',
                last_command_id TEXT,
                last_command_type TEXT,
                last_command_status TEXT,
                last_command_summary TEXT
            );

            CREATE TABLE IF NOT EXISTS bridge_command_queue (
                command_id TEXT PRIMARY KEY,
                journey_id TEXT NOT NULL DEFAULT '',
                command_type TEXT NOT NULL DEFAULT '',
                status TEXT NOT NULL DEFAULT 'queued',
                payload_json TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                expires_at_ms INTEGER NOT NULL DEFAULT 0,
                updated_at_ist TEXT NOT NULL DEFAULT '',
                result_summary TEXT,
                field_results_json TEXT NOT NULL DEFAULT '[]'
            );
            ",
        )?;

        if current_version < 2 {
            let has_route_confirmed: bool = tx
                .prepare(
                    "SELECT 1 FROM pragma_table_info('journeys') WHERE name = 'route_confirmed'",
                )?
                .exists([])?;
            if !has_route_confirmed {
                tx.execute(
                    "ALTER TABLE journeys ADD COLUMN route_confirmed INTEGER NOT NULL DEFAULT 0",
                    [],
                )?;
            }
        }

        let has_station_verified: bool = tx
            .prepare("SELECT 1 FROM pragma_table_info('stations') WHERE name = 'verified'")?
            .exists([])?;
        if !has_station_verified {
            tx.execute(
                "ALTER TABLE stations ADD COLUMN verified INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }

        let has_state_transition: bool = tx
            .prepare(
                "SELECT 1 FROM pragma_table_info('activity_log') WHERE name = 'state_transition'",
            )?
            .exists([])?;
        if !has_state_transition {
            tx.execute(
                "ALTER TABLE activity_log ADD COLUMN state_transition TEXT",
                [],
            )?;
        }

        let has_activity_success: bool = tx
            .prepare("SELECT 1 FROM pragma_table_info('activity_log') WHERE name = 'success'")?
            .exists([])?;
        if !has_activity_success {
            tx.execute(
                "ALTER TABLE activity_log ADD COLUMN success INTEGER NOT NULL DEFAULT 1",
                [],
            )?;
        }

        for (table, col, ddl) in [
            (
                "stations",
                "aliases_json",
                "ALTER TABLE stations ADD COLUMN aliases_json TEXT NOT NULL DEFAULT '[]'",
            ),
            (
                "stations",
                "updated_at_ist",
                "ALTER TABLE stations ADD COLUMN updated_at_ist TEXT NOT NULL DEFAULT ''",
            ),
            (
                "train_routes_cache",
                "provider_id",
                "ALTER TABLE train_routes_cache ADD COLUMN provider_id TEXT NOT NULL DEFAULT ''",
            ),
            (
                "train_routes_cache",
                "ttl_minutes",
                "ALTER TABLE train_routes_cache ADD COLUMN ttl_minutes INTEGER NOT NULL DEFAULT 1440",
            ),
            (
                "bridge_state",
                "last_successful_sync_ist",
                "ALTER TABLE bridge_state ADD COLUMN last_successful_sync_ist TEXT",
            ),
            (
                "bridge_state",
                "last_command_id",
                "ALTER TABLE bridge_state ADD COLUMN last_command_id TEXT",
            ),
            (
                "bridge_state",
                "last_command_type",
                "ALTER TABLE bridge_state ADD COLUMN last_command_type TEXT",
            ),
            (
                "bridge_state",
                "last_command_status",
                "ALTER TABLE bridge_state ADD COLUMN last_command_status TEXT",
            ),
            (
                "bridge_state",
                "last_command_summary",
                "ALTER TABLE bridge_state ADD COLUMN last_command_summary TEXT",
            ),
            (
                "bridge_command_queue",
                "journey_id",
                "ALTER TABLE bridge_command_queue ADD COLUMN journey_id TEXT NOT NULL DEFAULT ''",
            ),
            (
                "bridge_command_queue",
                "command_type",
                "ALTER TABLE bridge_command_queue ADD COLUMN command_type TEXT NOT NULL DEFAULT ''",
            ),
            (
                "bridge_command_queue",
                "status",
                "ALTER TABLE bridge_command_queue ADD COLUMN status TEXT NOT NULL DEFAULT 'queued'",
            ),
            (
                "bridge_command_queue",
                "expires_at_ms",
                "ALTER TABLE bridge_command_queue ADD COLUMN expires_at_ms INTEGER NOT NULL DEFAULT 0",
            ),
            (
                "bridge_command_queue",
                "updated_at_ist",
                "ALTER TABLE bridge_command_queue ADD COLUMN updated_at_ist TEXT NOT NULL DEFAULT ''",
            ),
            (
                "bridge_command_queue",
                "result_summary",
                "ALTER TABLE bridge_command_queue ADD COLUMN result_summary TEXT",
            ),
            (
                "bridge_command_queue",
                "field_results_json",
                "ALTER TABLE bridge_command_queue ADD COLUMN field_results_json TEXT NOT NULL DEFAULT '[]'",
            ),
        ] {
            let exists: bool = tx
                .prepare(&format!(
                    "SELECT 1 FROM pragma_table_info('{table}') WHERE name = '{col}'"
                ))?
                .exists([])?;
            if !exists {
                tx.execute(ddl, [])?;
            }
        }

        {
            let mut stmt = tx.prepare(
                "INSERT INTO stations (code, name, city, state, aliases_json, source, dataset_version, updated_at_ist, verified)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(code) DO UPDATE SET
                    name = excluded.name,
                    city = excluded.city,
                    state = excluded.state,
                    aliases_json = excluded.aliases_json,
                    source = excluded.source,
                    dataset_version = excluded.dataset_version,
                    updated_at_ist = excluded.updated_at_ist,
                    verified = excluded.verified",
            )?;
            for st in &stations {
                let aliases_json = serde_json::to_string(&st.aliases)?;
                stmt.execute(params![
                    st.code,
                    st.name,
                    st.city,
                    st.state,
                    aliases_json,
                    st.source,
                    st.dataset_version,
                    st.updated_at_ist,
                    i32::from(st.verified)
                ])?;
            }
        }

        tx.execute("PRAGMA user_version = 7", [])?;
        tx.commit()?;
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
                boarding_station, boarding_date, origin_date_confirmed, route_confirmed,
                travel_class, passengers_protected, automatic_mode, lead_time_minutes, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)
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
                route_confirmed = excluded.route_confirmed,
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
                i32::from(journey.route_confirmed),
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
                    boarding_station, boarding_date, origin_date_confirmed, route_confirmed,
                    travel_class, passengers_protected, automatic_mode, lead_time_minutes, created_at
             FROM journeys
             ORDER BY created_at DESC",
        )?;

        let rows = stmt.query_map([], |row| {
            let travel_class_str: String = row.get(13)?;
            let passengers_protected: String = row.get(14)?;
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
                row.get::<_, i32>(12)? != 0,
                travel_class_str,
                passengers_protected,
                row.get::<_, i32>(15)? != 0,
                row.get::<_, u32>(16)?,
                row.get::<_, i64>(17)?,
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
                route_confirmed,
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
                route_confirmed,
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

    pub fn search_stations(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<StationRecord>, StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        let mut stmt = conn.prepare(
            "SELECT code, name, city, state, aliases_json, source, dataset_version, updated_at_ist, verified
             FROM stations
             ORDER BY code ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let aliases_str: String = row.get(4)?;
            let aliases: Vec<String> = serde_json::from_str(&aliases_str).unwrap_or_default();
            Ok(StationRecord {
                code: row.get(0)?,
                name: row.get(1)?,
                city: row.get(2)?,
                state: row.get(3)?,
                aliases,
                source: row.get(5)?,
                dataset_version: row.get(6)?,
                updated_at_ist: row.get(7)?,
                verified: row.get::<_, i32>(8)? != 0,
            })
        })?;
        let mut all = Vec::new();
        for r in rows {
            all.push(r?);
        }
        Ok(search_in_memory(&all, query, limit))
    }

    pub fn cache_train_route(&self, info: &TrainScheduleInfo) -> Result<(), StorageError> {
        let payload_json = serde_json::to_string(info)?;
        let freshness_str = serde_json::to_string(&info.freshness)?;
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        conn.execute(
            "INSERT INTO train_routes_cache (train_number, payload_json, provider_id, source, retrieved_at_ist, freshness, ttl_minutes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(train_number) DO UPDATE SET
                payload_json = excluded.payload_json,
                provider_id = excluded.provider_id,
                source = excluded.source,
                retrieved_at_ist = excluded.retrieved_at_ist,
                freshness = excluded.freshness,
                ttl_minutes = excluded.ttl_minutes",
            params![
                info.train_number,
                payload_json,
                info.source,
                info.source,
                info.retrieved_at_ist,
                freshness_str,
                DEFAULT_CACHE_TTL_MINUTES
            ],
        )?;
        Ok(())
    }

    pub fn get_cached_train_route(
        &self,
        train_number: &str,
    ) -> Result<Option<TrainScheduleInfo>, StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        let row_opt: Option<(String, i64)> = conn
            .query_row(
                "SELECT payload_json, ttl_minutes FROM train_routes_cache WHERE train_number = ?1",
                params![train_number.trim()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        match row_opt {
            Some((json, ttl)) => {
                let mut info: TrainScheduleInfo = serde_json::from_str(&json)?;
                if info.freshness != FreshnessStatus::OfflineReference {
                    info.freshness =
                        evaluate_cache_freshness(&info.retrieved_at_ist, ist_now(), ttl);
                }
                info.is_live = false;
                Ok(Some(info))
            }
            None => Ok(None),
        }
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

    pub fn get_bool_setting(&self, key: &str, default: bool) -> Result<bool, StorageError> {
        match self.get_setting(key)? {
            Some(v) => Ok(v == "true"),
            None => Ok(default),
        }
    }

    pub fn set_bool_setting(&self, key: &str, value: bool) -> Result<(), StorageError> {
        self.set_setting(key, if value { "true" } else { "false" })
    }

    pub fn insert_activity(&self, entry: &ActivityEntry) -> Result<(), StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        conn.execute(
            "INSERT INTO activity_log (id, timestamp_ist, timestamp_ms, journey_id, job_id, level, action, state_transition, success, message)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                entry.id,
                entry.timestamp_ist,
                entry.timestamp_ms,
                entry.journey_id,
                entry.job_id,
                entry.level.as_str(),
                entry.action,
                entry.state_transition,
                i32::from(entry.success),
                entry.message,
            ],
        )?;
        Ok(())
    }

    pub fn list_activity(&self, limit: usize) -> Result<Vec<ActivityEntry>, StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        let mut stmt = conn.prepare(
            "SELECT id, timestamp_ist, timestamp_ms, journey_id, job_id, level, action, state_transition, success, message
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
                state_transition: row.get(7)?,
                success: row.get::<_, i32>(8)? != 0,
                message: row.get(9)?,
            })
        })?;
        let mut items = Vec::new();
        for r in rows {
            items.push(r?);
        }
        Ok(items)
    }

    pub fn create_backup(&self, dest_path: &Path) -> Result<BackupSummary, StorageError> {
        let path_str = dest_path.to_string_lossy();
        if path_str.trim().is_empty() {
            return Err(StorageError::Backup("Backup path cannot be empty.".into()));
        }
        if dest_path.is_dir() {
            return Err(StorageError::Backup(
                "Backup path must be a file path, not a directory.".into(),
            ));
        }
        if let Some(parent) = dest_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let tmp_name = format!(
            "{}.tmp.{}",
            dest_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("tatkalx_backup.sqlite3"),
            uuid::Uuid::new_v4()
        );
        let staging_path = dest_path.with_file_name(tmp_name);

        let backup_res = (|| -> Result<(), StorageError> {
            let src_conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
            let mut dst_conn = Connection::open(&staging_path)?;
            let backup = Backup::new(&src_conn, &mut dst_conn)?;
            backup.run_to_completion(100, Duration::from_millis(10), None)?;
            Ok(())
        })();

        if let Err(err) = backup_res {
            let _ = std::fs::remove_file(&staging_path);
            return Err(err);
        }

        let meta = match validate_backup_file(&staging_path) {
            Ok(meta) => meta,
            Err(err) => {
                let _ = std::fs::remove_file(&staging_path);
                return Err(err);
            }
        };

        if dest_path.exists() {
            std::fs::remove_file(dest_path).map_err(|e| {
                let _ = std::fs::remove_file(&staging_path);
                StorageError::Io(e)
            })?;
        }
        if let Err(err) = std::fs::rename(&staging_path, dest_path) {
            let _ = std::fs::remove_file(&staging_path);
            return Err(StorageError::Io(err));
        }

        let size_bytes = std::fs::metadata(dest_path)?.len();
        let file_name = dest_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("tatkalx-backup.sqlite3")
            .to_string();
        let created_at_ist = ist_now().to_rfc3339();

        let _ = self.insert_activity(&ActivityEntry {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp_ist: created_at_ist.clone(),
            timestamp_ms: ist_now().timestamp_millis(),
            journey_id: None,
            job_id: None,
            level: ActivityLevel::Info,
            action: "backup_created".into(),
            state_transition: None,
            success: true,
            message: format!(
                "Created SQLite backup '{}' ({} journeys, {} jobs).",
                file_name, meta.journey_count, meta.job_count
            ),
        });

        Ok(BackupSummary {
            path: dest_path.to_string_lossy().to_string(),
            file_name,
            size_bytes,
            schema_version: meta.schema_version,
            journey_count: meta.journey_count,
            job_count: meta.job_count,
            activity_count: meta.activity_count,
            created_at_ist,
            dpapi_note: "Passenger records remain encrypted with Windows DPAPI (current Windows user account). Restoring on a different Windows account cannot decrypt DPAPI passenger payloads.".into(),
        })
    }

    pub fn restore_from_backup(
        &self,
        backup_path: &Path,
        safety_backup_dir: &Path,
    ) -> Result<RestoreSummary, StorageError> {
        let meta = validate_backup_file(backup_path)?;

        // First test-restore into a temporary database file and run migrations to
        // guarantee the backup is valid and upgradeable before touching live data.
        let stage_path = std::env::temp_dir().join(format!(
            "tatkalx_restore_stage_{}.sqlite3",
            uuid::Uuid::new_v4()
        ));
        std::fs::copy(backup_path, &stage_path)?;
        let stage_open_res = Storage::open(&stage_path);
        if let Err(err) = stage_open_res {
            let _ = std::fs::remove_file(&stage_path);
            let _ = std::fs::remove_file(stage_path.with_extension("sqlite3-wal"));
            let _ = std::fs::remove_file(stage_path.with_extension("sqlite3-shm"));
            return Err(StorageError::Backup(format!(
                "Backup failed staging migration check: {err}"
            )));
        }
        drop(stage_open_res);

        // Create a safety backup of current live data before overwriting.
        std::fs::create_dir_all(safety_backup_dir)?;
        let safety_name = format!("pre-restore-{}.sqlite3", ist_now().format("%Y%m%d-%H%M%S"));
        let safety_path = safety_backup_dir.join(safety_name);
        if let Err(err) = self.create_backup(&safety_path) {
            let _ = std::fs::remove_file(&stage_path);
            let _ = std::fs::remove_file(stage_path.with_extension("sqlite3-wal"));
            let _ = std::fs::remove_file(stage_path.with_extension("sqlite3-shm"));
            return Err(StorageError::Backup(format!(
                "Failed to create pre-restore safety backup: {err}"
            )));
        }

        let restore_res = (|| -> Result<(), StorageError> {
            let stage_conn = Connection::open_with_flags(
                &stage_path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            let mut live_conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
            let backup = Backup::new(&stage_conn, &mut live_conn)?;
            backup.run_to_completion(100, Duration::from_millis(10), None)?;
            Ok(())
        })();

        let _ = std::fs::remove_file(&stage_path);
        let _ = std::fs::remove_file(stage_path.with_extension("sqlite3-wal"));
        let _ = std::fs::remove_file(stage_path.with_extension("sqlite3-shm"));

        restore_res?;

        let now = ist_now();
        let _ = self.insert_activity(&ActivityEntry {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp_ist: now.to_rfc3339(),
            timestamp_ms: now.timestamp_millis(),
            journey_id: None,
            job_id: None,
            level: ActivityLevel::Info,
            action: "backup_restored".into(),
            state_transition: None,
            success: true,
            message: format!(
                "Restored SQLite backup '{}' ({} journeys, {} jobs). Safety backup saved.",
                meta.file_name, meta.journey_count, meta.job_count
            ),
        });

        Ok(RestoreSummary {
            restored_from: backup_path.to_string_lossy().to_string(),
            safety_backup_path: safety_path.to_string_lossy().to_string(),
            journey_count: meta.journey_count,
            job_count: meta.job_count,
            activity_count: meta.activity_count,
            dpapi_warning: meta.dpapi_warning,
        })
    }

    pub fn save_pnr_record(&self, record: &PnrRecord) -> Result<(), StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        conn.execute(
            "INSERT INTO pnr_records (id, journey_id, pnr_number, train_number, journey_date, confirmed_by_user, status_note, created_at_ist)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
                pnr_number = excluded.pnr_number,
                status_note = excluded.status_note,
                confirmed_by_user = excluded.confirmed_by_user",
            params![
                record.id,
                record.journey_id,
                record.pnr_number,
                record.train_number,
                record.journey_date,
                i32::from(record.confirmed_by_user),
                record.status_note,
                record.created_at_ist
            ],
        )?;
        drop(conn);
        let now = ist_now();
        let _ = self.insert_activity(&ActivityEntry {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp_ist: now.to_rfc3339(),
            timestamp_ms: now.timestamp_millis(),
            journey_id: Some(record.journey_id.clone()),
            job_id: None,
            level: ActivityLevel::Success,
            action: "pnr_saved".into(),
            state_transition: None,
            success: true,
            message: format!(
                "Saved user-confirmed PNR for train {} ({}).",
                record.train_number, record.journey_date
            ),
        });
        Ok(())
    }

    pub fn list_pnr_records(&self) -> Result<Vec<PnrRecord>, StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        let mut stmt = conn.prepare(
            "SELECT id, journey_id, pnr_number, train_number, journey_date, confirmed_by_user, status_note, created_at_ist
             FROM pnr_records ORDER BY created_at_ist DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(PnrRecord {
                id: r.get(0)?,
                journey_id: r.get(1)?,
                pnr_number: r.get(2)?,
                train_number: r.get(3)?,
                journey_date: r.get(4)?,
                confirmed_by_user: r.get::<_, i32>(5)? != 0,
                status_note: r.get(6)?,
                created_at_ist: r.get(7)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn delete_pnr_record(&self, id: &str) -> Result<(), StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        conn.execute("DELETE FROM pnr_records WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn update_bridge_state(&self, update: &BridgeStateUpdate<'_>) -> Result<(), StorageError> {
        let fields_json = serde_json::to_string(update.field_results)?;
        let cmd_status_str = update.command_status.map(|s| s.as_str().to_string());
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        conn.execute(
            "INSERT INTO bridge_state (
                id, connected, page_state, last_event_type, last_event_ist,
                last_successful_sync_ist, last_summary, detected_pnr, field_results_json,
                last_command_id, last_command_status, last_command_summary
             )
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?6)
             ON CONFLICT(id) DO UPDATE SET
                connected = excluded.connected,
                page_state = excluded.page_state,
                last_event_type = excluded.last_event_type,
                last_event_ist = excluded.last_event_ist,
                last_successful_sync_ist = COALESCE(excluded.last_successful_sync_ist, bridge_state.last_successful_sync_ist),
                last_summary = excluded.last_summary,
                detected_pnr = COALESCE(excluded.detected_pnr, bridge_state.detected_pnr),
                field_results_json = CASE
                    WHEN excluded.field_results_json = '[]' THEN bridge_state.field_results_json
                    ELSE excluded.field_results_json
                END,
                last_command_id = COALESCE(excluded.last_command_id, bridge_state.last_command_id),
                last_command_status = COALESCE(excluded.last_command_status, bridge_state.last_command_status),
                last_command_summary = CASE
                    WHEN excluded.last_command_id IS NOT NULL THEN excluded.last_summary
                    ELSE bridge_state.last_command_summary
                END",
            params![
                i32::from(update.connected),
                update.page_state,
                update.event_type,
                update.timestamp_ist,
                update.successful_sync_ist,
                update.summary,
                update.detected_pnr,
                fields_json,
                update.command_id,
                cmd_status_str
            ],
        )?;
        Ok(())
    }

    pub fn get_bridge_state(&self) -> Result<NativeBridgeState, StorageError> {
        let now_ms = ist_now().timestamp_millis();
        let _ = self.expire_stale_bridge_commands(now_ms);

        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        let pending_count: usize = conn.query_row(
            "SELECT COUNT(*) FROM bridge_command_queue WHERE status IN ('queued', 'delivered', 'executing')",
            [],
            |r| r.get::<_, i64>(0),
        )? as usize;

        let latest_cmd = conn
            .query_row(
                "SELECT command_id, command_type, status, result_summary, field_results_json
                 FROM bridge_command_queue ORDER BY created_at_ms DESC, rowid DESC LIMIT 1",
                [],
                |r| {
                    let cid: String = r.get(0)?;
                    let ctype: String = r.get(1)?;
                    let status_raw: String = r.get(2)?;
                    let summary: Option<String> = r.get(3)?;
                    let fields_json: String = r.get(4)?;
                    Ok((
                        cid,
                        ctype,
                        BridgeCommandStatus::from_db(&status_raw),
                        summary,
                        fields_json,
                    ))
                },
            )
            .optional()?;

        let row_opt = conn
            .query_row(
                "SELECT connected, page_state, last_event_type, last_event_ist, last_successful_sync_ist,
                        last_summary, detected_pnr, last_command_id, last_command_status, last_command_summary
                 FROM bridge_state WHERE id = 1",
                [],
                |r| {
                    let connected = r.get::<_, i32>(0)? != 0;
                    let page_state: String = r.get(1)?;
                    let last_event_type: Option<String> = r.get(2)?;
                    let last_event_ist: Option<String> = r.get(3)?;
                    let last_successful_sync_ist: Option<String> = r.get(4)?;
                    let last_summary: Option<String> = r.get(5)?;
                    let detected_pnr: Option<String> = r.get(6)?;
                    let state_cmd_id: Option<String> = r.get(7)?;
                    let state_cmd_status: Option<String> = r.get(8)?;
                    let state_cmd_summary: Option<String> = r.get(9)?;
                    Ok((
                        connected,
                        page_state,
                        last_event_type,
                        last_event_ist,
                        last_successful_sync_ist,
                        last_summary,
                        detected_pnr,
                        state_cmd_id,
                        state_cmd_status,
                        state_cmd_summary,
                    ))
                },
            )
            .optional()?;

        let (cmd_id, cmd_type, cmd_status, cmd_summary, cmd_fields_json) = match latest_cmd {
            Some((id, ctype, st, sum, fjson)) => (Some(id), Some(ctype), Some(st), sum, fjson),
            None => (None, None, None, None, "[]".to_string()),
        };

        let scoped_field_results: Vec<FieldVerificationResult> =
            serde_json::from_str(&cmd_fields_json).unwrap_or_default();

        match row_opt {
            Some((
                connected,
                page_state,
                last_event_type,
                last_event_ist,
                last_successful_sync_ist,
                last_summary,
                detected_pnr,
                state_cmd_id,
                state_cmd_status,
                state_cmd_summary,
            )) => Ok(NativeBridgeState {
                connected,
                host_registered: false,
                registered_extension_id: None,
                page_state,
                last_event_type,
                last_event_ist,
                last_successful_sync_ist,
                last_summary,
                detected_pnr,
                field_results: scoped_field_results,
                pending_command_count: pending_count,
                last_command_id: cmd_id.or(state_cmd_id),
                last_command_type: cmd_type,
                last_command_status: cmd_status.or_else(|| {
                    state_cmd_status
                        .as_deref()
                        .map(BridgeCommandStatus::from_db)
                }),
                last_command_summary: cmd_summary.or(state_cmd_summary),
            }),
            None => Ok(NativeBridgeState {
                page_state: "UnknownPage".to_string(),
                field_results: scoped_field_results,
                pending_command_count: pending_count,
                last_command_id: cmd_id,
                last_command_type: cmd_type,
                last_command_status: cmd_status,
                last_command_summary: cmd_summary,
                ..NativeBridgeState::default()
            }),
        }
    }

    pub fn enqueue_bridge_command(&self, cmd: &PendingBridgeCommand) -> Result<(), StorageError> {
        let now = ist_now();
        let now_ms = now.timestamp_millis();
        let _ = self.expire_stale_bridge_commands(now_ms);

        let journey_id = cmd
            .journey_prep
            .as_ref()
            .map(|j| j.journey_id.as_str())
            .or_else(|| cmd.passenger_prep.as_ref().map(|p| p.journey_id.as_str()))
            .unwrap_or("");
        let json = serde_json::to_string(cmd)?;

        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        let active_exists: bool = conn
            .prepare(
                "SELECT 1 FROM bridge_command_queue
                 WHERE journey_id = ?1 AND command_type = ?2
                   AND status IN ('queued', 'delivered', 'executing')
                   AND expires_at_ms > ?3",
            )?
            .exists(params![journey_id, cmd.command_type, now_ms])?;

        if active_exists {
            return Err(StorageError::Backup(format!(
                "A '{}' command for this journey is already active.",
                cmd.command_type
            )));
        }

        conn.execute(
            "INSERT INTO bridge_command_queue (
                command_id, journey_id, command_type, status, payload_json,
                created_at_ms, expires_at_ms, updated_at_ist
             ) VALUES (?1, ?2, ?3, 'queued', ?4, ?5, ?6, ?7)",
            params![
                cmd.command_id,
                journey_id,
                cmd.command_type,
                json,
                now_ms,
                now_ms + BRIDGE_COMMAND_TTL_MS,
                now.to_rfc3339()
            ],
        )?;
        // Clear any stale field diagnostics from prior commands immediately when queuing.
        conn.execute(
            "UPDATE bridge_state
             SET field_results_json = '[]',
                 last_command_id = ?1,
                 last_command_type = ?2,
                 last_command_status = 'queued',
                 last_command_summary = 'Queued in TatkalX; waiting for Chrome extension pickup.'
             WHERE id = 1",
            params![cmd.command_id, cmd.command_type],
        )?;
        Ok(())
    }

    pub fn claim_next_bridge_command(
        &self,
        now_ms: i64,
    ) -> Result<Option<PendingBridgeCommand>, StorageError> {
        let _ = self.expire_stale_bridge_commands(now_ms);
        let mut conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        let tx = conn.transaction()?;
        let row_opt: Option<(String, String)> = tx
            .query_row(
                "SELECT command_id, payload_json FROM bridge_command_queue
                 WHERE status = 'queued' AND expires_at_ms > ?1
                 ORDER BY created_at_ms ASC LIMIT 1",
                params![now_ms],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((id, json)) = row_opt {
            tx.execute(
                "UPDATE bridge_command_queue SET status = 'delivered', updated_at_ist = ?2
                 WHERE command_id = ?1",
                params![id, ist_now().to_rfc3339()],
            )?;
            tx.commit()?;
            let cmd: PendingBridgeCommand = serde_json::from_str(&json)?;
            Ok(Some(cmd))
        } else {
            tx.commit()?;
            Ok(None)
        }
    }

    pub fn update_bridge_command_status(
        &self,
        command_id: &str,
        status: BridgeCommandStatus,
        summary: Option<&str>,
        field_results: &[FieldVerificationResult],
        updated_at_ist: &str,
    ) -> Result<(), StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        let cmd_type: Option<String> = conn
            .query_row(
                "SELECT command_type FROM bridge_command_queue WHERE command_id = ?1",
                params![command_id],
                |r| r.get(0),
            )
            .optional()?;

        let filtered: Vec<FieldVerificationResult> = match cmd_type.as_deref() {
            Some("PrepareJourney") => field_results
                .iter()
                .filter(|f| !f.field.starts_with("passenger"))
                .cloned()
                .collect(),
            Some("PreparePassengers") => field_results
                .iter()
                .filter(|f| f.field.starts_with("passenger"))
                .cloned()
                .collect(),
            _ => field_results.to_vec(),
        };

        let fields_json = serde_json::to_string(&filtered)?;
        conn.execute(
            "UPDATE bridge_command_queue
             SET status = ?2,
                 result_summary = COALESCE(?3, result_summary),
                 field_results_json = CASE WHEN ?4 = '[]' THEN field_results_json ELSE ?4 END,
                 updated_at_ist = ?5
             WHERE command_id = ?1",
            params![
                command_id,
                status.as_str(),
                summary,
                fields_json,
                updated_at_ist
            ],
        )?;
        Ok(())
    }

    pub fn expire_stale_bridge_commands(&self, now_ms: i64) -> Result<usize, StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockPoisoned)?;
        let count = conn.execute(
            "UPDATE bridge_command_queue
             SET status = 'expired',
                 result_summary = COALESCE(result_summary, 'Command expired before execution completed.'),
                 updated_at_ist = ?2
             WHERE status IN ('queued', 'delivered', 'executing')
               AND expires_at_ms > 0 AND expires_at_ms <= ?1",
            params![now_ms, ist_now().to_rfc3339()],
        )?;
        Ok(count)
    }
}

pub fn validate_backup_file(path: &Path) -> Result<BackupMetadata, StorageError> {
    if !path.exists() || !path.is_file() {
        return Err(StorageError::Backup(
            "Backup file does not exist or is not a regular file.".into(),
        ));
    }
    let size_bytes = std::fs::metadata(path)?.len();
    if size_bytes < 100 {
        return Err(StorageError::Backup(
            "Backup file is too small to be a valid SQLite database.".into(),
        ));
    }

    {
        use std::io::Read;
        let mut f = std::fs::File::open(path)?;
        let mut header = [0u8; 16];
        f.read_exact(&mut header)?;
        if &header != b"SQLite format 3\0" {
            return Err(StorageError::Backup(
                "Invalid backup file: not a SQLite 3 database.".into(),
            ));
        }
    }

    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;

    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .map_err(|e| StorageError::Backup(format!("Integrity check failed: {e}")))?;
    if integrity.to_lowercase() != "ok" {
        return Err(StorageError::Backup(format!(
            "Backup failed SQLite integrity check: {integrity}"
        )));
    }

    let schema_version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if !(1..=7).contains(&schema_version) {
        return Err(StorageError::Backup(format!(
            "Unsupported backup schema version: {schema_version}"
        )));
    }

    for table in ["journeys", "schedule_jobs", "activity_log", "app_settings"] {
        let exists: Option<String> = conn
            .query_row(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?1",
                params![table],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(StorageError::Backup(format!(
                "Backup is missing required table '{table}'."
            )));
        }
    }

    let journey_count: usize =
        conn.query_row("SELECT COUNT(*) FROM journeys", [], |r| r.get::<_, i64>(0))? as usize;
    let job_count: usize = conn.query_row("SELECT COUNT(*) FROM schedule_jobs", [], |r| {
        r.get::<_, i64>(0)
    })? as usize;
    let activity_count: usize = conn.query_row("SELECT COUNT(*) FROM activity_log", [], |r| {
        r.get::<_, i64>(0)
    })? as usize;

    let mut stmt = conn.prepare("SELECT passengers_protected FROM journeys")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut unreadable_journeys = 0usize;
    for row in rows {
        let protected = row?;
        if unprotect_string(&protected).is_err() {
            unreadable_journeys += 1;
        }
    }

    let dpapi_compatible = unreadable_journeys == 0;
    let dpapi_warning = if dpapi_compatible {
        None
    } else {
        Some(format!(
            "{unreadable_journeys} journey(s) have DPAPI-encrypted passenger data that cannot be decrypted on this Windows user account."
        ))
    };

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("tatkalx-backup.sqlite3")
        .to_string();

    Ok(BackupMetadata {
        file_name,
        path: path.to_string_lossy().to_string(),
        size_bytes,
        schema_version,
        journey_count,
        job_count,
        activity_count,
        dpapi_compatible,
        unreadable_journeys,
        dpapi_warning,
        integrity_ok: true,
    })
}

pub fn list_backups_in_dir(dir: &Path) -> Result<Vec<BackupMetadata>, StorageError> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut items: Vec<(std::time::SystemTime, BackupMetadata)> = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path: PathBuf = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("sqlite3") {
            continue;
        }
        if let Ok(meta) = validate_backup_file(&path) {
            let modified = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            items.push((modified, meta));
        }
    }
    items.sort_by_key(|a| std::cmp::Reverse(a.0));
    Ok(items.into_iter().map(|(_, m)| m).collect())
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
            route_confirmed: true,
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

    #[test]
    fn seeds_stations_and_caches_train_routes_across_v2_migration() {
        let store = Storage::open_in_memory().expect("in-memory db");
        let results = store.search_stations("ndls", 5).expect("search stations");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].code, "NDLS");
        // Station directory is unverified offline reference data, never falsely marked verified
        assert!(!results[0].verified);

        let provider = crate::train_provider::ReferenceFixtureProvider;
        let info = crate::train_provider::TrainDataProvider::lookup_train(&provider, "12301")
            .expect("lookup")
            .expect("12301");
        store.cache_train_route(&info).expect("cache route");
        let cached = store
            .get_cached_train_route("12301")
            .expect("get cached")
            .expect("cached exists");
        assert_eq!(cached.origin_station, "HWH");
        assert_eq!(cached.destination_station, "NDLS");
    }

    #[test]
    fn stations_preserve_unverified_status_across_reopen() {
        let db_path = std::env::temp_dir().join(format!(
            "tatkalx_station_verified_{}.sqlite3",
            uuid::Uuid::new_v4()
        ));

        {
            let store = Storage::open(&db_path).expect("open db");
            let all = store.search_stations("", 100).expect("search all");
            assert_eq!(all.len(), 60);
            assert!(all.iter().all(|s| !s.verified));
        }

        {
            let reopened = Storage::open(&db_path).expect("reopen db");
            let ndls = reopened.search_stations("NDLS", 5).expect("search ndls");
            assert_eq!(ndls.len(), 1);
            assert!(!ndls[0].verified);
        }

        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(db_path.with_extension("sqlite3-wal"));
        let _ = std::fs::remove_file(db_path.with_extension("sqlite3-shm"));
    }

    #[test]
    fn failed_v2_migration_rolls_back_and_preserves_v1_database() {
        let db_path = std::env::temp_dir().join(format!(
            "tatkalx_v1_rollback_{}.sqlite3",
            uuid::Uuid::new_v4()
        ));

        // Create a v1 database with a DPAPI-protected journey and a trigger that forces v2 station seeding to fail.
        {
            let conn = Connection::open(&db_path).expect("open v1 db");
            conn.execute_batch(
                "
                CREATE TABLE journeys (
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
                CREATE TABLE stations (
                    code TEXT PRIMARY KEY,
                    name TEXT NOT NULL,
                    city TEXT NOT NULL,
                    state TEXT NOT NULL,
                    source TEXT NOT NULL,
                    dataset_version TEXT NOT NULL
                );
                CREATE TRIGGER abort_station_seed
                BEFORE INSERT ON stations
                BEGIN
                    SELECT RAISE(ABORT, 'simulated migration failure');
                END;
                PRAGMA user_version = 1;
                ",
            )
            .expect("create v1 schema");

            let passengers_protected = protect_string(
                r#"[{"id":"p1","name":"Riya Sen","age":26,"gender":"Female","berth":"Lower"}]"#,
            )
            .expect("dpapi protect");
            conn.execute(
                "INSERT INTO journeys (
                    id, label, train_number, train_name, from_station, to_station,
                    journey_date, origin_departure_date, origin_departure_time,
                    boarding_station, boarding_date, origin_date_confirmed,
                    travel_class, passengers_protected, automatic_mode, lead_time_minutes, created_at
                ) VALUES ('j-v1', 'Legacy', '12301', 'Rajdhani', 'HWH', 'NDLS', '2027-02-10', '2027-02-10', '16:50', NULL, NULL, 1, '\"3A\"', ?1, 0, 10, 1700000000000)",
                params![passengers_protected],
            )
            .expect("insert v1 journey");
        }

        // Opening Storage triggers v2 migration, which fails on station seeding and must roll back.
        let err = Storage::open(&db_path)
            .err()
            .expect("migration should fail");
        assert!(matches!(err, StorageError::Db(_)));

        // Verify v1 database is still intact, user_version remained 1, and DPAPI passenger data is preserved.
        {
            let conn = Connection::open(&db_path).expect("reopen v1 db");
            let version: i64 = conn
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .expect("user_version");
            assert_eq!(version, 1);
            let has_route_confirmed: bool = conn
                .prepare(
                    "SELECT 1 FROM pragma_table_info('journeys') WHERE name = 'route_confirmed'",
                )
                .expect("pragma")
                .exists([])
                .expect("exists");
            assert!(!has_route_confirmed);
            let protected: String = conn
                .query_row(
                    "SELECT passengers_protected FROM journeys WHERE id = 'j-v1'",
                    [],
                    |r| r.get(0),
                )
                .expect("query v1 journey");
            let decrypted = unprotect_string(&protected).expect("decrypt v1 passenger");
            assert!(decrypted.contains("Riya Sen"));
        }

        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(db_path.with_extension("sqlite3-wal"));
        let _ = std::fs::remove_file(db_path.with_extension("sqlite3-shm"));
    }

    #[test]
    fn provider_failure_does_not_corrupt_existing_saved_journey() {
        let store = Storage::open_in_memory().expect("in-memory db");
        let journey = make_journey();
        let job = build_schedule_job(&journey, ist_now()).expect("build job");
        store
            .upsert_journey_and_schedule_tx(&journey, &job)
            .expect("save initial journey");

        // Simulate provider failure via lookup_with_fallback
        let failing_res = crate::train_provider::lookup_with_fallback(
            &FailingTestProvider,
            &journey.train_number,
        );
        assert!(failing_res.schedule.is_none());
        assert!(failing_res.manual_fallback_required);

        // Existing saved journey and schedule job must remain intact
        let loaded = store.list_journeys().expect("list journeys");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, journey.id);
        let jobs = store.list_schedule_jobs().expect("list jobs");
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].id, job.id);
    }

    struct FailingTestProvider;

    impl crate::train_provider::TrainDataProvider for FailingTestProvider {
        fn provider_id(&self) -> &'static str {
            "failing-test"
        }

        fn provider_name(&self) -> &'static str {
            "Failing Test Provider"
        }

        fn is_live_provider(&self) -> bool {
            false
        }

        fn capabilities(&self) -> crate::train_provider::ProviderCapabilities {
            crate::train_provider::ProviderCapabilities {
                supports_station_search: false,
                supports_train_search: true,
                supports_train_routes: true,
                supports_running_status: false,
                supports_seat_availability: false,
            }
        }

        fn search_trains(
            &self,
            _query: &crate::train_provider::TrainSearchQuery,
        ) -> Result<
            Vec<crate::train_provider::TrainSearchResult>,
            crate::train_provider::TrainProviderError,
        > {
            Err(
                crate::train_provider::TrainProviderError::ProviderUnavailable {
                    reason: "Simulated provider failure".into(),
                },
            )
        }

        fn lookup_train(
            &self,
            _train_number: &str,
        ) -> Result<Option<TrainScheduleInfo>, crate::train_provider::TrainProviderError> {
            Err(
                crate::train_provider::TrainProviderError::ProviderUnavailable {
                    reason: "Simulated outage".to_string(),
                },
            )
        }
    }

    #[test]
    fn v2_to_v3_migration_preserves_existing_activity_logs() {
        let db_path =
            std::env::temp_dir().join(format!("tatkalx_v2_to_v3_{}.sqlite3", uuid::Uuid::new_v4()));

        {
            let conn = Connection::open(&db_path).expect("open v2 db");
            conn.execute_batch(
                "
                CREATE TABLE journeys (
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
                    route_confirmed INTEGER NOT NULL DEFAULT 0,
                    travel_class TEXT NOT NULL,
                    passengers_protected TEXT NOT NULL,
                    automatic_mode INTEGER NOT NULL DEFAULT 0,
                    lead_time_minutes INTEGER NOT NULL DEFAULT 10,
                    created_at INTEGER NOT NULL
                );
                CREATE TABLE activity_log (
                    id TEXT PRIMARY KEY,
                    timestamp_ist TEXT NOT NULL,
                    timestamp_ms INTEGER NOT NULL,
                    journey_id TEXT,
                    job_id TEXT,
                    level TEXT NOT NULL,
                    action TEXT NOT NULL,
                    message TEXT NOT NULL
                );
                INSERT INTO activity_log (id, timestamp_ist, timestamp_ms, journey_id, job_id, level, action, message)
                VALUES ('a-v2', '2026-12-16T08:00:00+05:30', 1700000000000, 'j-1', 'job-1', 'info', 'schedule_armed', 'Armed in v2');
                PRAGMA user_version = 2;
                ",
            )
            .expect("create v2 schema");
        }

        {
            let store = Storage::open(&db_path).expect("upgrade v2 -> v3");
            let logs = store.list_activity(10).expect("list activity");
            assert_eq!(logs.len(), 1);
            assert_eq!(logs[0].id, "a-v2");
            assert_eq!(logs[0].state_transition, None);
            assert!(logs[0].success);

            let conn = store.conn.lock().expect("lock");
            let ver: i64 = conn
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .expect("user_version");
            assert_eq!(ver, 7);
        }

        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(db_path.with_extension("sqlite3-wal"));
        let _ = std::fs::remove_file(db_path.with_extension("sqlite3-shm"));
    }

    #[test]
    fn persists_app_settings_across_reopen() {
        let db_path =
            std::env::temp_dir().join(format!("tatkalx_settings_{}.sqlite3", uuid::Uuid::new_v4()));

        {
            let store = Storage::open(&db_path).expect("open db");
            assert!(store
                .get_bool_setting("notifications_enabled", true)
                .unwrap());
            store
                .set_bool_setting("notifications_enabled", false)
                .unwrap();
            store.set_bool_setting("close_to_tray", false).unwrap();
            store.set_bool_setting("start_minimized", true).unwrap();
        }

        {
            let reopened = Storage::open(&db_path).expect("reopen db");
            assert!(!reopened
                .get_bool_setting("notifications_enabled", true)
                .unwrap());
            assert!(!reopened.get_bool_setting("close_to_tray", true).unwrap());
            assert!(reopened.get_bool_setting("start_minimized", false).unwrap());
        }

        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(db_path.with_extension("sqlite3-wal"));
        let _ = std::fs::remove_file(db_path.with_extension("sqlite3-shm"));
    }

    #[test]
    fn v3_to_v4_migration_preserves_journeys_dpapi_and_logs() {
        let db_path =
            std::env::temp_dir().join(format!("tatkalx_v3_v4_{}.sqlite3", uuid::Uuid::new_v4()));

        let passengers_json = serde_json::to_string(&vec![Passenger {
            id: "p-1".into(),
            name: "Asha Rao".into(),
            age: 29,
            gender: crate::journey::Gender::Female,
            berth: "Lower".into(),
        }])
        .expect("serialize passengers");
        let protected_passengers = protect_string(&passengers_json).expect("protect passengers");

        {
            let conn = Connection::open(&db_path).expect("open raw v3 db");
            conn.execute_batch(
                "
                CREATE TABLE journeys (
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
                    route_confirmed INTEGER NOT NULL DEFAULT 0,
                    travel_class TEXT NOT NULL,
                    passengers_protected TEXT NOT NULL,
                    automatic_mode INTEGER NOT NULL DEFAULT 0,
                    lead_time_minutes INTEGER NOT NULL DEFAULT 10,
                    created_at INTEGER NOT NULL
                );
                CREATE TABLE schedule_jobs (
                    id TEXT PRIMARY KEY,
                    journey_id TEXT NOT NULL UNIQUE,
                    idempotency_key TEXT NOT NULL UNIQUE,
                    status TEXT NOT NULL,
                    opening_time_ist TEXT NOT NULL,
                    trigger_time_ist TEXT NOT NULL,
                    opening_timestamp_ms INTEGER NOT NULL,
                    trigger_timestamp_ms INTEGER NOT NULL,
                    source_date TEXT NOT NULL DEFAULT '',
                    precision TEXT NOT NULL DEFAULT 'estimated',
                    calculation_note TEXT NOT NULL DEFAULT '',
                    lead_time_minutes INTEGER NOT NULL,
                    last_error TEXT,
                    triggered_at TEXT,
                    updated_at INTEGER NOT NULL
                );
                CREATE TABLE activity_log (
                    id TEXT PRIMARY KEY,
                    timestamp_ist TEXT NOT NULL,
                    timestamp_ms INTEGER NOT NULL,
                    journey_id TEXT,
                    job_id TEXT,
                    level TEXT NOT NULL,
                    action TEXT NOT NULL,
                    state_transition TEXT,
                    success INTEGER NOT NULL DEFAULT 1,
                    message TEXT NOT NULL
                );
                CREATE TABLE stations (
                    code TEXT PRIMARY KEY,
                    name TEXT NOT NULL,
                    city TEXT NOT NULL,
                    state TEXT NOT NULL,
                    source TEXT NOT NULL,
                    dataset_version TEXT NOT NULL,
                    verified INTEGER NOT NULL DEFAULT 0
                );
                CREATE TABLE train_routes_cache (
                    train_number TEXT PRIMARY KEY,
                    payload_json TEXT NOT NULL,
                    source TEXT NOT NULL,
                    retrieved_at_ist TEXT NOT NULL,
                    freshness TEXT NOT NULL
                );
                CREATE TABLE app_settings (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL,
                    updated_at INTEGER NOT NULL
                );
                PRAGMA user_version = 3;
                ",
            )
            .expect("create v3 schema");

            conn.execute(
                "INSERT INTO journeys (
                    id, label, train_number, train_name, from_station, to_station,
                    journey_date, origin_departure_date, origin_departure_time,
                    boarding_station, boarding_date, origin_date_confirmed, route_confirmed,
                    travel_class, passengers_protected, automatic_mode, lead_time_minutes, created_at
                ) VALUES (?1, 'V3 Trip', '12301', 'Howrah Rajdhani', 'HWH', 'NDLS',
                          '2026-12-20', '2026-12-20', '16:50', '', '', 1, 1, '\"3A\"', ?2, 0, 10, 1700000000000)",
                params!["j-v3", protected_passengers],
            )
            .expect("insert v3 journey");

            conn.execute(
                "INSERT INTO activity_log (id, timestamp_ist, timestamp_ms, journey_id, job_id, level, action, state_transition, success, message)
                 VALUES ('a-v3', '2026-12-16T08:00:00+05:30', 1700000000000, 'j-v3', NULL, 'info', 'journey_saved', NULL, 1, 'Saved in v3')",
                [],
            )
            .expect("insert v3 log");
        }

        {
            let store = Storage::open(&db_path).expect("upgrade v3 -> v4");
            let journeys = store.list_journeys().expect("list journeys");
            assert_eq!(journeys.len(), 1);
            assert_eq!(journeys[0].id, "j-v3");
            assert_eq!(journeys[0].passengers.len(), 1);
            assert_eq!(journeys[0].passengers[0].name, "Asha Rao");

            let logs = store.list_activity(10).expect("list activity");
            assert_eq!(logs.len(), 1);
            assert_eq!(logs[0].id, "a-v3");

            let alias_hits = store.search_stations("Allahabad", 5).expect("search alias");
            assert!(!alias_hits.is_empty());
            assert_eq!(alias_hits[0].code, "PRYJ");
            assert!(!alias_hits[0].verified);

            let conn = store.conn.lock().expect("lock");
            let ver: i64 = conn
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .expect("user_version");
            assert_eq!(ver, 7);
        }

        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(db_path.with_extension("sqlite3-wal"));
        let _ = std::fs::remove_file(db_path.with_extension("sqlite3-shm"));
    }

    #[test]
    fn stale_cache_returns_stale_when_ttl_expired() {
        let db_path = std::env::temp_dir().join(format!(
            "tatkalx_stale_cache_{}.sqlite3",
            uuid::Uuid::new_v4()
        ));

        {
            let store = Storage::open(&db_path).expect("open db");
            let info = crate::train_provider::TrainScheduleInfo {
                train_number: "12951".into(),
                train_name: "Mumbai Rajdhani".into(),
                origin_station: "MMCT".into(),
                destination_station: "NDLS".into(),
                route: vec![],
                operating_days: None,
                origin_departure_time: Some("17:00".into()),
                source: "MockLiveProvider".into(),
                retrieved_at_ist: "2024-01-01T10:00:00+05:30".into(),
                freshness: crate::train_provider::FreshnessStatus::Live,
                is_live: true,
            };
            store.cache_train_route(&info).expect("cache train route");

            let cached = store
                .get_cached_train_route("12951")
                .expect("get cached")
                .expect("some");
            assert_eq!(
                cached.freshness,
                crate::train_provider::FreshnessStatus::Stale
            );
            assert!(!cached.is_live);
        }

        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(db_path.with_extension("sqlite3-wal"));
        let _ = std::fs::remove_file(db_path.with_extension("sqlite3-shm"));
    }

    #[test]
    fn backup_creation_validation_and_restore_preserves_encrypted_passengers() {
        let base_dir =
            std::env::temp_dir().join(format!("tatkalx_backup_suite_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&base_dir).expect("mkdir");
        let db_path = base_dir.join("live.sqlite3");
        let backup_path = base_dir.join("tatkalx-backup-1.sqlite3");
        let safety_dir = base_dir.join("safety");

        let journey = make_journey();
        let job = build_schedule_job(&journey, ist_now()).expect("build job");

        let store = Storage::open(&db_path).expect("open live db");
        store.upsert_journey(&journey).expect("save journey");
        store.upsert_schedule_job(&job).expect("save job");

        let summary = store.create_backup(&backup_path).expect("create backup");
        assert_eq!(summary.journey_count, 1);
        assert_eq!(summary.job_count, 1);
        assert!(backup_path.exists());

        // Verify backup does not contain plaintext passenger PII
        let raw_backup = Connection::open(&backup_path).expect("raw backup");
        let protected: String = raw_backup
            .query_row(
                "SELECT passengers_protected FROM journeys WHERE id = ?1",
                params![journey.id],
                |r| r.get(0),
            )
            .expect("raw row");
        assert!(!protected.contains("Riya Sen"));
        drop(raw_backup);

        // Mutate live database by deleting the journey
        store
            .delete_journey(&journey.id)
            .expect("delete live journey");
        assert!(store.list_journeys().expect("list").is_empty());

        // Restore from backup and verify safety backup + restored DPAPI passenger data
        let restore = store
            .restore_from_backup(&backup_path, &safety_dir)
            .expect("restore");
        assert_eq!(restore.journey_count, 1);
        assert!(Path::new(&restore.safety_backup_path).exists());

        let restored_journeys = store.list_journeys().expect("restored list");
        assert_eq!(restored_journeys.len(), 1);
        assert_eq!(restored_journeys[0].passengers[0].name, "Riya Sen");
        assert_eq!(restored_journeys[0].passengers[0].berth, "Side Lower");

        drop(store);
        let _ = std::fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn corrupted_backup_is_rejected_and_preserves_live_database() {
        let base_dir =
            std::env::temp_dir().join(format!("tatkalx_corrupt_suite_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&base_dir).expect("mkdir");
        let db_path = base_dir.join("live.sqlite3");
        let bad_backup = base_dir.join("corrupted.sqlite3");
        let safety_dir = base_dir.join("safety");

        let journey = make_journey();
        let job = build_schedule_job(&journey, ist_now()).expect("build job");
        let store = Storage::open(&db_path).expect("open live db");
        store.upsert_journey(&journey).expect("save journey");
        store.upsert_schedule_job(&job).expect("save job");

        std::fs::write(&bad_backup, b"not a valid sqlite database at all").expect("write bad file");

        assert!(validate_backup_file(&bad_backup).is_err());
        assert!(store.restore_from_backup(&bad_backup, &safety_dir).is_err());
        // Live database must remain completely intact
        assert_eq!(store.list_journeys().expect("list").len(), 1);

        // Passing a directory as backup destination must fail without creating anything
        assert!(store.create_backup(&base_dir).is_err());

        drop(store);
        let _ = std::fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn validate_backup_reports_dpapi_warning_for_unreadable_payload() {
        let base_dir =
            std::env::temp_dir().join(format!("tatkalx_dpapi_warn_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&base_dir).expect("mkdir");
        let db_path = base_dir.join("live.sqlite3");
        let backup_path = base_dir.join("other-user-backup.sqlite3");

        let journey = make_journey();
        let job = build_schedule_job(&journey, ist_now()).expect("build job");
        let store = Storage::open(&db_path).expect("open live db");
        store.upsert_journey(&journey).expect("save journey");
        store.upsert_schedule_job(&job).expect("save job");
        store.create_backup(&backup_path).expect("create backup");
        drop(store);

        // Simulate a DPAPI blob encrypted by a different Windows user account
        let raw_conn = Connection::open(&backup_path).expect("open raw backup");
        raw_conn
            .execute(
                "UPDATE journeys SET passengers_protected = 'dpapi:AAAA' WHERE id = ?1",
                params![journey.id],
            )
            .expect("corrupt dpapi payload");
        drop(raw_conn);

        let meta = validate_backup_file(&backup_path).expect("validate backup");
        assert!(meta.integrity_ok);
        assert!(!meta.dpapi_compatible);
        assert_eq!(meta.unreadable_journeys, 1);
        assert!(meta.dpapi_warning.is_some());

        let _ = std::fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn pnr_records_persist_without_pii_in_activity_logs() {
        let store = Storage::open_in_memory().expect("db");
        let journey = make_journey();
        store.upsert_journey(&journey).expect("save journey");

        let pnr = crate::copilot::build_pnr_record(
            &journey.id,
            "4123456789",
            &journey.train_number,
            &journey.journey_date,
            "",
        )
        .expect("build pnr");
        store.save_pnr_record(&pnr).expect("save pnr");

        let list = store.list_pnr_records().expect("list pnr");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].pnr_number, "4123456789");
        assert!(list[0].confirmed_by_user);

        let logs = store.list_activity(10).expect("logs");
        assert!(!logs.is_empty());
        assert!(!logs[0].message.contains("Riya Sen"));
    }
}
