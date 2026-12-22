import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { loadJourneys as loadLegacyJourneys, saveJourneys as saveLegacyJourneys } from "./storage";
import type {
  AutomationSnapshot,
  BackupMetadata,
  BackupSummary,
  ChromeStatus,
  CopilotPreparationPlan,
  Journey,
  PnrDetectionResult,
  ProviderMetadata,
  RestoreSummary,
  RouteValidationReport,
  ScheduleJob,
  StationSearchResponse,
  TrainLookupResponse,
  TrainSearchQuery,
  TrainSearchResponse,
} from "./types";

export const OFFICIAL_IRCTC_URL = "https://www.irctc.co.in/nget/train-search";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function normalizeJourney(raw: Partial<Journey> & Pick<Journey, "id" | "trainNumber" | "trainName" | "from" | "to" | "journeyDate" | "travelClass">): Journey {
  return {
    id: raw.id,
    label: raw.label ?? "",
    trainNumber: raw.trainNumber,
    trainName: raw.trainName,
    from: raw.from,
    to: raw.to,
    journeyDate: raw.journeyDate,
    originDepartureDate: raw.originDepartureDate ?? null,
    originDepartureTime: raw.originDepartureTime ?? null,
    boardingStation: raw.boardingStation ?? null,
    boardingDate: raw.boardingDate ?? null,
    originDateConfirmed: raw.originDateConfirmed ?? false,
    routeConfirmed: raw.routeConfirmed ?? false,
    travelClass: raw.travelClass,
    passengers: raw.passengers ?? [],
    automaticMode: raw.automaticMode ?? false,
    leadTimeMinutes: raw.leadTimeMinutes ?? 10,
    createdAt: raw.createdAt ?? Date.now(),
  };
}

export const UNSUPPORTED_TATKAL_CLASSES: ReadonlySet<string> = new Set(["1A", "EC"]);

export function computeIstOpeningPreview(j: Journey): {
  openingDate: Date;
  triggerDate: Date;
  sourceDate: string;
  precision: "confirmed" | "estimated";
  openingTimeIstLabel: string;
  triggerTimeIstLabel: string;
} | null {
  if (UNSUPPORTED_TATKAL_CLASSES.has(j.travelClass)) return null;
  const sourceDate = j.originDepartureDate?.trim() || j.journeyDate?.trim();
  if (!sourceDate) return null;

  const [y, m, d] = sourceDate.split("-").map(Number);
  if (!y || !m || !d) return null;

  // Previous calendar day in IST (+05:30)
  const baseUtc = Date.UTC(y, m - 1, d);
  const prevDay = new Date(baseUtc - 86400000);
  const py = prevDay.getUTCFullYear();
  const pm = String(prevDay.getUTCMonth() + 1).padStart(2, "0");
  const pd = String(prevDay.getUTCDate()).padStart(2, "0");
  const hour =
    j.travelClass === "SL" || j.travelClass === "FC" || j.travelClass === "2S" ? "11" : "10";

  const openingIso = `${py}-${pm}-${pd}T${hour}:00:00+05:30`;
  const openingDate = new Date(openingIso);
  if (Number.isNaN(openingDate.getTime())) return null;

  const leadMs = (j.leadTimeMinutes ?? 10) * 60_000;
  const triggerDate = new Date(openingDate.getTime() - leadMs);

  const fmt = new Intl.DateTimeFormat("en-IN", {
    timeZone: "Asia/Kolkata",
    day: "2-digit",
    month: "short",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    hour12: true,
  });

  const precision = j.originDepartureDate?.trim() && j.originDateConfirmed ? "confirmed" : "estimated";

  return {
    openingDate,
    triggerDate,
    sourceDate,
    precision,
    openingTimeIstLabel: `${fmt.format(openingDate)} IST`,
    triggerTimeIstLabel: `${fmt.format(triggerDate)} IST`,
  };
}

function browserFallbackSnapshot(): AutomationSnapshot {
  const journeys = loadLegacyJourneys().map(normalizeJourney);
  const jobs: ScheduleJob[] = journeys.map((j) => {
    const preview = computeIstOpeningPreview(j);
    const openingMs = preview?.openingDate.getTime() ?? 0;
    const triggerMs = preview?.triggerDate.getTime() ?? 0;
    return {
      id: `job-${j.id}`,
      journeyId: j.id,
      idempotencyKey: `${j.id}:web`,
      status: j.automaticMode ? "scheduled" : "disabled",
      openingTimeIst: preview?.openingDate.toISOString() ?? "",
      triggerTimeIst: preview?.triggerDate.toISOString() ?? "",
      openingTimestampMs: openingMs,
      triggerTimestampMs: triggerMs,
      sourceDate: preview?.sourceDate ?? j.journeyDate,
      precision: preview?.precision ?? "estimated",
      calculationNote: "Web preview mode: native background scheduler requires the Tauri desktop app.",
      leadTimeMinutes: j.leadTimeMinutes,
      lastError: null,
      triggeredAt: null,
      updatedAt: Date.now(),
    };
  });
  return {
    journeys,
    jobs,
    readinessReports: journeys.map((j) => ({
      journeyId: j.id,
      isReady:
        j.passengers.length >= 1 &&
        j.passengers.length <= 4 &&
        !UNSUPPORTED_TATKAL_CLASSES.has(j.travelClass) &&
        Boolean(j.originDepartureDate?.trim()) &&
        j.originDateConfirmed &&
        j.routeConfirmed,
      checks: [],
      blockingReasons: [],
    })),
    browserReadiness: {
      ready: true,
      handler: "Browser window.open",
      detail: "Web preview mode.",
    },
    chromeStatus: {
      installed: false,
      executablePath: null,
      isRunning: false,
      isDefaultHttpsBrowser: false,
      tabReuseSupported: false,
      passwordManagerNote: "Chrome detection requires the Tauri Windows desktop app.",
      detail: "Web preview mode.",
    },
    bridgeState: {
      connected: false,
      hostRegistered: false,
      registeredExtensionId: null,
      pageState: "UnknownPage",
      lastEventType: null,
      lastEventIst: null,
      lastSuccessfulSyncIst: null,
      lastSummary: null,
      detectedPnr: null,
      fieldResults: [],
      pendingCommandCount: 0,
      lastCommandId: null,
      lastCommandType: null,
      lastCommandStatus: null,
      lastCommandSummary: null,
    },
    pnrRecords: [],
    activityLog: [],
    paused: false,
    protectionMode: "Prototype-only localStorage (web preview — launch Tauri desktop for SQLite + DPAPI)",
    autostartEnabled: false,
    settings: {
      notificationsEnabled: true,
      closeToTray: true,
      startMinimized: false,
      autostartEnabled: false,
    },
    providerMetadata: DEFAULT_PREVIEW_PROVIDER_METADATA,
  };
}

const DEFAULT_PREVIEW_PROVIDER_METADATA: ProviderMetadata = {
  providerId: "web-preview",
  providerName: "Web Preview (Manual Entry)",
  documentationUrl: null,
  isLive: false,
  freshnessWindowMinutes: 360,
  capabilities: {
    supportsStationSearch: false,
    supportsTrainSearch: false,
    supportsTrainRoutes: false,
    supportsRunningStatus: false,
    supportsSeatAvailability: false,
  },
  healthStatus: "offlineReference",
  credentialsConfigured: false,
  statusNote: "Web preview mode. Launch the Tauri desktop app for SQLite caching and offline reference lookups.",
};

export async function loadAutomationSnapshot(): Promise<AutomationSnapshot> {
  if (!isTauriRuntime()) {
    return browserFallbackSnapshot();
  }
  const legacy = loadLegacyJourneys().map(normalizeJourney);
  if (legacy.length > 0) {
    const imported = await invoke<AutomationSnapshot>("import_legacy_journeys", { journeys: legacy });
    localStorage.removeItem("tatkalx.journeys.v1");
    return imported;
  }
  return invoke<AutomationSnapshot>("get_automation_snapshot");
}

export async function saveJourneyNative(journey: Journey): Promise<AutomationSnapshot> {
  if (!isTauriRuntime()) {
    const current = loadLegacyJourneys().map(normalizeJourney);
    const exists = current.some((j) => j.id === journey.id);
    const next = exists ? current.map((j) => (j.id === journey.id ? journey : j)) : [journey, ...current];
    saveLegacyJourneys(next);
    return browserFallbackSnapshot();
  }
  return invoke<AutomationSnapshot>("save_journey", { journey });
}

export async function deleteJourneyNative(journeyId: string): Promise<AutomationSnapshot> {
  if (!isTauriRuntime()) {
    const next = loadLegacyJourneys().filter((j) => j.id !== journeyId);
    saveLegacyJourneys(next);
    return browserFallbackSnapshot();
  }
  return invoke<AutomationSnapshot>("delete_journey", { journeyId });
}

export async function duplicateJourneyNative(journeyId: string): Promise<AutomationSnapshot> {
  if (!isTauriRuntime()) {
    const current = loadLegacyJourneys().map(normalizeJourney);
    const orig = current.find((j) => j.id === journeyId);
    if (orig) {
      const copy = normalizeJourney({
        ...orig,
        id: crypto.randomUUID(),
        label: orig.label ? `${orig.label} (Copy)` : `${orig.trainNumber} Copy`,
        automaticMode: false,
        originDateConfirmed: false,
        routeConfirmed: false,
        createdAt: Date.now(),
      });
      saveLegacyJourneys([copy, ...current]);
    }
    return browserFallbackSnapshot();
  }
  return invoke<AutomationSnapshot>("duplicate_journey", { journeyId });
}

export async function updateAppSettingsNative(settings: {
  notificationsEnabled: boolean;
  closeToTray: boolean;
  startMinimized: boolean;
}): Promise<AutomationSnapshot> {
  if (!isTauriRuntime()) return browserFallbackSnapshot();
  return invoke<AutomationSnapshot>("update_app_settings", settings);
}

export async function setSchedulerPausedNative(paused: boolean): Promise<AutomationSnapshot> {
  if (!isTauriRuntime()) return browserFallbackSnapshot();
  return invoke<AutomationSnapshot>("set_scheduler_paused", { paused });
}

export async function cancelScheduleJobNative(jobId: string): Promise<AutomationSnapshot> {
  if (!isTauriRuntime()) return browserFallbackSnapshot();
  return invoke<AutomationSnapshot>("cancel_schedule_job", { jobId });
}

export async function completeScheduleJobNative(jobId: string): Promise<AutomationSnapshot> {
  if (!isTauriRuntime()) return browserFallbackSnapshot();
  return invoke<AutomationSnapshot>("complete_schedule_job", { jobId });
}

export async function runLatePreparationNative(jobId: string): Promise<AutomationSnapshot> {
  if (!isTauriRuntime()) return browserFallbackSnapshot();
  return invoke<AutomationSnapshot>("run_late_preparation", { jobId });
}

export async function openOfficialIrctcNowNative(): Promise<void> {
  if (!isTauriRuntime()) {
    window.open(OFFICIAL_IRCTC_URL, "_blank", "noopener,noreferrer");
    return;
  }
  return invoke<void>("open_official_irctc_now");
}

export async function setAutostartEnabledNative(enabled: boolean): Promise<boolean> {
  if (!isTauriRuntime()) return false;
  return invoke<boolean>("set_autostart_enabled", { enabled });
}

export async function hideMainWindowNative(): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke<void>("hide_main_window");
}

export async function quitAppNative(): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke<void>("quit_app");
}

export async function subscribeAutomationEvents(onUpdate: () => void): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  return listen("tatkalx:automation-updated", () => {
    onUpdate();
  });
}

export async function searchStationsNative(query: string): Promise<StationSearchResponse> {
  if (!isTauriRuntime()) {
    return {
      query,
      results: [],
      provenance: {
        source: "Web preview (offline reference station list available in Tauri desktop)",
        license: "Unverified internal reference data",
        version: "2026.1-ref",
        updatedAtIst: "2026-04-01 00:00:00 IST",
      },
    };
  }
  return invoke<StationSearchResponse>("search_stations", { query });
}

export async function searchTrainsNative(query: TrainSearchQuery): Promise<TrainSearchResponse> {
  if (!isTauriRuntime()) {
    return {
      results: [],
      provider: DEFAULT_PREVIEW_PROVIDER_METADATA,
      manualFallbackRequired: true,
      notice: "Train search requires the Tauri desktop backend. Enter train details manually.",
    };
  }
  return invoke<TrainSearchResponse>("search_trains", { query });
}

export async function lookupTrainNative(
  trainNumber: string,
  forceRefresh = false
): Promise<TrainLookupResponse> {
  if (!isTauriRuntime()) {
    return {
      trainNumber,
      schedule: null,
      providerId: "web-preview",
      providerName: "Web Preview (Manual Entry)",
      isLive: false,
      manualFallbackRequired: true,
      notice: "Train lookup requires the Tauri desktop backend. Enter route details manually.",
    };
  }
  return invoke<TrainLookupResponse>("lookup_train", { trainNumber, forceRefresh });
}

export async function validateJourneyRouteNative(
  journey: Journey
): Promise<RouteValidationReport> {
  if (!isTauriRuntime()) {
    return {
      status: "unverified",
      originStation: journey.from,
      effectiveBoardingStation: journey.boardingStation || journey.from,
      destinationStation: journey.to,
      boardingDayOffset: 0,
      freshness: "unverified",
      manualConfirmationRequired: true,
      note: "Web preview mode: confirm route and originating departure date manually.",
    };
  }
  return invoke<RouteValidationReport>("validate_journey_route", { journey });
}

export async function createDatabaseBackupNative(): Promise<BackupSummary> {
  if (!isTauriRuntime()) {
    throw new Error("SQLite backup requires the Tauri desktop app.");
  }
  return invoke<BackupSummary>("create_database_backup");
}

export async function listDatabaseBackupsNative(): Promise<BackupMetadata[]> {
  if (!isTauriRuntime()) return [];
  return invoke<BackupMetadata[]>("list_database_backups");
}

export async function restoreDatabaseBackupNative(
  fileName: string
): Promise<[RestoreSummary, AutomationSnapshot]> {
  if (!isTauriRuntime()) {
    throw new Error("SQLite restore requires the Tauri desktop app.");
  }
  return invoke<[RestoreSummary, AutomationSnapshot]>("restore_database_backup", { fileName });
}

export async function openIrctcInChromeNative(): Promise<ChromeStatus> {
  if (!isTauriRuntime()) {
    window.open(OFFICIAL_IRCTC_URL, "_blank", "noopener,noreferrer");
    return {
      installed: false,
      executablePath: null,
      isRunning: false,
      isDefaultHttpsBrowser: false,
      tabReuseSupported: false,
      passwordManagerNote: "Web preview opened a browser tab.",
      detail: "Web preview mode.",
    };
  }
  return invoke<ChromeStatus>("open_irctc_in_chrome");
}

export async function prepareCopilotPlanNative(
  journeyId: string
): Promise<CopilotPreparationPlan> {
  if (!isTauriRuntime()) {
    throw new Error("Copilot plan requires the Tauri desktop app.");
  }
  return invoke<CopilotPreparationPlan>("prepare_copilot_plan", { journeyId });
}

export async function detectBookingPnrNative(
  confirmationText: string
): Promise<PnrDetectionResult> {
  if (!isTauriRuntime()) {
    return {
      detectedPnr: null,
      confirmedEvidenceFound: false,
      requiresUserConfirmation: true,
      message: "PNR detection requires the Tauri desktop backend.",
      liveTrackingAvailable: false,
    };
  }
  return invoke<PnrDetectionResult>("detect_booking_pnr", { confirmationText });
}

export async function saveBookingPnrNative(params: {
  journeyId: string;
  pnrNumber: string;
  trainNumber: string;
  journeyDate: string;
  statusNote: string;
}): Promise<AutomationSnapshot> {
  if (!isTauriRuntime()) {
    throw new Error("Saving PNR records requires the Tauri desktop app.");
  }
  return invoke<AutomationSnapshot>("save_booking_pnr", params);
}

export async function deleteBookingPnrNative(id: string): Promise<AutomationSnapshot> {
  if (!isTauriRuntime()) {
    throw new Error("Deleting PNR records requires the Tauri desktop app.");
  }
  return invoke<AutomationSnapshot>("delete_booking_pnr", { id });
}

export async function registerChromeBridgeNative(
  extensionId: string
): Promise<AutomationSnapshot> {
  if (!isTauriRuntime()) {
    throw new Error("Native Messaging registration requires the Tauri desktop app.");
  }
  return invoke<AutomationSnapshot>("register_chrome_bridge", { extensionId });
}

export async function unregisterChromeBridgeNative(): Promise<AutomationSnapshot> {
  if (!isTauriRuntime()) {
    throw new Error("Native Messaging removal requires the Tauri desktop app.");
  }
  return invoke<AutomationSnapshot>("unregister_chrome_bridge");
}

export async function queueBridgeJourneyPrepNative(
  journeyId: string
): Promise<AutomationSnapshot> {
  if (!isTauriRuntime()) {
    throw new Error("Chrome extension bridge requires the Tauri desktop app.");
  }
  return invoke<AutomationSnapshot>("queue_bridge_journey_prep", { journeyId });
}

export async function queueBridgePassengerPrepNative(
  journeyId: string
): Promise<AutomationSnapshot> {
  if (!isTauriRuntime()) {
    throw new Error("Chrome extension bridge requires the Tauri desktop app.");
  }
  return invoke<AutomationSnapshot>("queue_bridge_passenger_prep", { journeyId });
}
