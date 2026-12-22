import { useCallback, useEffect, useState } from "react";
import {
  UNSUPPORTED_TATKAL_CLASSES,
  cancelScheduleJobNative,
  completeScheduleJobNative,
  computeIstOpeningPreview,
  createDatabaseBackupNative,
  deleteBookingPnrNative,
  deleteJourneyNative,
  detectBookingPnrNative,
  duplicateJourneyNative,
  hideMainWindowNative,
  isTauriRuntime,
  listDatabaseBackupsNative,
  loadAutomationSnapshot,
  lookupTrainNative,
  normalizeJourney,
  openIrctcInChromeNative,
  openOfficialIrctcNowNative,
  prepareCopilotPlanNative,
  queueBridgeJourneyPrepNative,
  queueBridgePassengerPrepNative,
  quitAppNative,
  registerChromeBridgeNative,
  restoreDatabaseBackupNative,
  runLatePreparationNative,
  saveBookingPnrNative,
  saveJourneyNative,
  searchStationsNative,
  searchTrainsNative,
  setAutostartEnabledNative,
  setSchedulerPausedNative,
  subscribeAutomationEvents,
  unregisterChromeBridgeNative,
  updateAppSettingsNative,
  validateJourneyRouteNative,
} from "./backend";
import type {
  AutomationSnapshot,
  BackupMetadata,
  CopilotLoginState,
  CopilotPreparationPlan,
  CopilotStepStatus,
  FreshnessStatus,
  Journey,
  JourneyReadinessReport,
  Passenger,
  PnrDetectionResult,
  RouteValidationReport,
  ScheduleJob,
  ScheduleStatus,
  StationRecord,
  TrainLookupResponse,
  TrainSearchResponse,
  TrainSearchResult,
  TravelClass,
} from "./types";

function freshnessLabel(freshness: FreshnessStatus, isLive: boolean): string {
  switch (freshness) {
    case "live":
      return "Live";
    case "cached":
      return isLive ? "Cached (Live)" : "Cached";
    case "stale":
      return "Stale Cache";
    case "offlineReference":
      return "Offline Reference";
    case "unavailable":
      return "Unavailable";
    case "unverified":
    default:
      return "Unverified";
  }
}

const uid = () => crypto.randomUUID();
const classes: TravelClass[] = ["1A", "FC", "EC", "2A", "3A", "3E", "CC", "SL", "2S"];
const leadTimes = [0, 5, 10, 15, 30];
const berths = ["No preference", "Lower", "Middle", "Upper", "Side Lower", "Side Upper"];

type JourneyForm = Omit<Journey, "id" | "createdAt">;

const emptyForm = (): JourneyForm => ({
  label: "",
  trainNumber: "",
  trainName: "",
  from: "",
  to: "",
  journeyDate: "",
  originDepartureDate: "",
  originDepartureTime: "",
  boardingStation: "",
  boardingDate: "",
  originDateConfirmed: false,
  routeConfirmed: false,
  travelClass: "3A",
  passengers: [],
  automaticMode: false,
  leadTimeMinutes: 10,
});

function countdown(target: Date | null, now: number) {
  if (!target) return "Add a journey date";
  const diff = target.getTime() - now;
  if (diff <= 0) return "Booking window has opened";
  const days = Math.floor(diff / 86400000);
  const hours = Math.floor((diff % 86400000) / 3600000);
  const mins = Math.floor((diff % 3600000) / 60000);
  const secs = Math.floor((diff % 60000) / 1000);
  return `${days ? `${days}d ` : ""}${String(hours).padStart(2, "0")}:${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
}

function fmtDate(s: string) {
  return s
    ? new Date(`${s}T00:00:00+05:30`).toLocaleDateString("en-IN", {
        timeZone: "Asia/Kolkata",
        day: "2-digit",
        month: "short",
        year: "numeric",
      })
    : "Date not set";
}

function fmtIstIso(iso: string) {
  if (!iso) return "—";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return (
    new Intl.DateTimeFormat("en-IN", {
      timeZone: "Asia/Kolkata",
      day: "2-digit",
      month: "short",
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
      hour12: true,
    }).format(d) + " IST"
  );
}

function todayIstYmd() {
  return new Intl.DateTimeFormat("en-CA", {
    timeZone: "Asia/Kolkata",
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  }).format(new Date());
}

function statusLabel(status: ScheduleStatus): string {
  switch (status) {
    case "disabled":
      return "Disabled";
    case "scheduled":
      return "Scheduled";
    case "preparing":
      return "Preparing";
    case "browserReady":
      return "Browser ready";
    case "actionNeeded":
      return "Action needed";
    case "completed":
      return "Prep finished";
    case "missed":
      return "Missed";
    case "cancelled":
      return "Cancelled";
    case "failed":
      return "Failed";
  }
}

export default function App() {
  const [snapshot, setSnapshot] = useState<AutomationSnapshot>({
    journeys: [],
    jobs: [],
    readinessReports: [],
    browserReadiness: {
      ready: true,
      handler: null,
      detail: "Checking default browser…",
    },
    chromeStatus: {
      installed: false,
      executablePath: null,
      isRunning: false,
      isDefaultHttpsBrowser: false,
      tabReuseSupported: false,
      passwordManagerNote: "Checking Google Chrome installation…",
      detail: "Checking Google Chrome…",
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
    protectionMode: "Loading local store…",
    autostartEnabled: false,
    settings: {
      notificationsEnabled: true,
      closeToTray: true,
      startMinimized: false,
      autostartEnabled: false,
    },
    providerMetadata: {
      providerId: "loading",
      providerName: "Checking railway data provider…",
      documentationUrl: null,
      isLive: false,
      freshnessWindowMinutes: 360,
      capabilities: {
        supportsStationSearch: true,
        supportsTrainSearch: true,
        supportsTrainRoutes: true,
        supportsRunningStatus: false,
        supportsSeatAvailability: false,
      },
      healthStatus: "offlineReference",
      credentialsConfigured: false,
      statusNote: "Loading provider metadata…",
    },
  });
  const [selected, setSelected] = useState<string | null>(null);
  const [now, setNow] = useState(Date.now());
  const [modal, setModal] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  const [form, setForm] = useState<JourneyForm>(emptyForm());
  const [tab, setTab] = useState<
    "overview" | "journeys" | "automation" | "copilot" | "passengers" | "readiness"
  >("overview");
  const [notice, setNotice] = useState("");
  const [check, setCheck] = useState([true, false, false, false]);
  const [trainLookup, setTrainLookup] = useState<TrainLookupResponse | null>(null);
  const [routeReport, setRouteReport] = useState<RouteValidationReport | null>(null);
  const [trainSearchQuery, setTrainSearchQuery] = useState("");
  const [trainSearchResponse, setTrainSearchResponse] = useState<TrainSearchResponse | null>(null);
  const [trainSearchLoading, setTrainSearchLoading] = useState(false);
  const [trainSearchError, setTrainSearchError] = useState("");
  const [logJourneyFilter, setLogJourneyFilter] = useState<string>("all");
  const [logLevelFilter, setLogLevelFilter] = useState<string>("all");
  const [logTypeFilter, setLogTypeFilter] = useState<string>("all");
  const [backups, setBackups] = useState<BackupMetadata[]>([]);
  const [backupBusy, setBackupBusy] = useState(false);
  const [pendingRestore, setPendingRestore] = useState<BackupMetadata | null>(null);
  const [copilotLoginState, setCopilotLoginState] =
    useState<CopilotLoginState>("browserLaunching");
  const [copilotStepStatus, setCopilotStepStatus] = useState<CopilotStepStatus>("ready");
  const [copilotMessage, setCopilotMessage] = useState(
    "Select a prepared journey and open official IRCTC in your existing Chrome profile."
  );
  const [copilotPlan, setCopilotPlan] = useState<CopilotPreparationPlan | null>(null);
  const [copilotChecklistDone, setCopilotChecklistDone] = useState<boolean[]>([
    false,
    false,
    false,
    false,
  ]);
  const [retryAttempt, setRetryAttempt] = useState(0);
  const [retryActive, setRetryActive] = useState(false);
  const [retryCountdownSec, setRetryCountdownSec] = useState(0);
  const [retryMessage, setRetryMessage] = useState(
    "Network recovery idle. Bounded backoff (2.5s–30s, max 4 retries) stops before CAPTCHA/OTP or uncertain submissions."
  );
  const [pnrPasteText, setPnrPasteText] = useState("");
  const [pnrDetection, setPnrDetection] = useState<PnrDetectionResult | null>(null);
  const [manualPnrInput, setManualPnrInput] = useState("");
  const [manualPnrNote, setManualPnrNote] = useState("");
  const [bridgeExtensionId, setBridgeExtensionId] = useState("");

  const refresh = useCallback(async () => {
    try {
      const [next, backupList] = await Promise.all([
        loadAutomationSnapshot(),
        listDatabaseBackupsNative(),
      ]);
      setSnapshot(next);
      setBackups(backupList);
      setSelected((prev) =>
        prev && next.journeys.some((j) => j.id === prev) ? prev : (next.journeys[0]?.id ?? null)
      );
    } catch (err) {
      setNotice(`Failed to load schedules: ${String(err)}`);
    }
  }, []);

  useEffect(() => {
    void refresh();
    let unlisten: (() => void) | undefined;
    void subscribeAutomationEvents(() => {
      void refresh();
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      unlisten?.();
    };
  }, [refresh]);

  useEffect(() => {
    const t = window.setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, []);

  useEffect(() => {
    if (
      tab !== "copilot" ||
      (!snapshot.bridgeState.hostRegistered && snapshot.bridgeState.pendingCommandCount === 0)
    ) {
      return;
    }
    const poll = window.setInterval(() => {
      void refresh();
    }, 1500);
    return () => window.clearInterval(poll);
  }, [
    tab,
    snapshot.bridgeState.hostRegistered,
    snapshot.bridgeState.pendingCommandCount,
    refresh,
  ]);

  useEffect(() => {
    if (notice) {
      const t = window.setTimeout(() => setNotice(""), 3200);
      return () => clearTimeout(t);
    }
  }, [notice]);

  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") {
        if (pendingRestore && !backupBusy) {
          setPendingRestore(null);
        } else if (modal) {
          setModal(false);
        }
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [modal, pendingRestore, backupBusy]);

  useEffect(() => {
    if (!retryActive || retryCountdownSec <= 0) return;
    const timer = window.setTimeout(() => {
      setRetryCountdownSec((s) => s - 1);
    }, 1000);
    return () => window.clearTimeout(timer);
  }, [retryActive, retryCountdownSec]);

  useEffect(() => {
    if (retryActive && retryCountdownSec === 0) {
      setRetryActive(false);
      setRetryMessage(
        `Retry ${retryAttempt}/4 window reached. Click "Open Official IRCTC in Chrome" after verifying page state.`
      );
      setCopilotStepStatus("waitingForYou");
    }
  }, [retryActive, retryCountdownSec, retryAttempt]);

  async function handleOpenInChrome() {
    setCopilotLoginState("browserLaunching");
    setCopilotStepStatus("inProgress");
    try {
      const status = await openIrctcInChromeNative();
      setCopilotLoginState("loginPageDetected");
      setCopilotStepStatus("waitingForYou");
      setCopilotMessage(
        status.installed
          ? "Official IRCTC opened in your existing Chrome profile. Chrome Password Manager will handle saved credentials."
          : "Official IRCTC opened via fallback browser."
      );
      await refresh();
    } catch (err) {
      setCopilotLoginState("browserNotAvailable");
      setCopilotStepStatus("failed");
      setCopilotMessage(
        `Chrome launch unavailable: ${String(err)}. Use "Default Browser Fallback" or install Google Chrome.`
      );
    }
  }

  async function handlePrepareCopilotPlan(journeyId: string) {
    if (!isTauriRuntime()) {
      setNotice("Copilot backend plan requires the Tauri Windows desktop app.");
      return;
    }
    try {
      const plan = await prepareCopilotPlanNative(journeyId);
      setCopilotPlan(plan);
      setCopilotStepStatus(plan.stepStatus);
      setCopilotChecklistDone([false, false, false, false]);
      setNotice(
        plan.readyForAssistedPrep
          ? "Copilot preparation plan ready. Review fields before manual IRCTC submission."
          : "Journey has readiness blockers to resolve before IRCTC preparation."
      );
    } catch (err) {
      setNotice(`Copilot preparation failed: ${String(err)}`);
    }
  }

  function handleStartRecoverableRetry() {
    if (
      copilotLoginState === "waitingForCaptcha" ||
      copilotLoginState === "waitingForOtp" ||
      copilotLoginState === "authenticationRequired"
    ) {
      setRetryActive(false);
      setCopilotStepStatus("waitingForYou");
      setRetryMessage(
        "Automatic retry paused: CAPTCHA, OTP, or login requires your direct action in Chrome."
      );
      return;
    }
    if (retryAttempt >= 4) {
      setRetryActive(false);
      setCopilotStepStatus("failed");
      setRetryMessage("Maximum consecutive retries (4) reached. Check your connection and reset.");
      return;
    }
    const nextAttempt = retryAttempt + 1;
    const delaySec = Math.min(30, Math.round(2.5 * Math.pow(2, retryAttempt)));
    setRetryAttempt(nextAttempt);
    setRetryCountdownSec(delaySec);
    setRetryActive(true);
    setCopilotLoginState("connectionError");
    setCopilotStepStatus("inProgress");
    setRetryMessage(`Recoverable network retry ${nextAttempt}/4 in ${delaySec}s…`);
  }

  function handleCancelRetries() {
    setRetryActive(false);
    setRetryCountdownSec(0);
    setCopilotStepStatus("attentionRequired");
    setRetryMessage("Retries cancelled immediately by user.");
  }

  async function handleDetectPnr() {
    if (!pnrPasteText.trim()) {
      setNotice("Paste visible IRCTC booking confirmation text first.");
      return;
    }
    try {
      const res = await detectBookingPnrNative(pnrPasteText);
      setPnrDetection(res);
      if (res.detectedPnr) {
        setManualPnrInput(res.detectedPnr);
      }
      setNotice(res.message);
    } catch (err) {
      setNotice(`PNR detection failed: ${String(err)}`);
    }
  }

  async function handleSavePnr(journey: Journey) {
    if (!/^\d{10}$/.test(manualPnrInput.trim())) {
      setNotice("Enter a valid 10-digit PNR number before saving.");
      return;
    }
    try {
      const next = await saveBookingPnrNative({
        journeyId: journey.id,
        pnrNumber: manualPnrInput.trim(),
        trainNumber: journey.trainNumber,
        journeyDate: journey.journeyDate,
        statusNote: manualPnrNote,
      });
      setSnapshot(next);
      setPnrPasteText("");
      setPnrDetection(null);
      setManualPnrInput("");
      setManualPnrNote("");
      setNotice("Saved user-confirmed PNR locally.");
    } catch (err) {
      setNotice(`Failed to save PNR: ${String(err)}`);
    }
  }

  async function handleDeletePnr(id: string) {
    try {
      const next = await deleteBookingPnrNative(id);
      setSnapshot(next);
      setNotice("Removed saved PNR record.");
    } catch (err) {
      setNotice(`Failed to delete PNR: ${String(err)}`);
    }
  }

  async function handleRegisterBridge() {
    try {
      const next = await registerChromeBridgeNative(bridgeExtensionId.trim());
      setSnapshot(next);
      setNotice("Registered Chrome Native Messaging host (com.tatkalx.bridge).");
    } catch (err) {
      setNotice(`Bridge registration failed: ${String(err)}`);
    }
  }

  async function handleUnregisterBridge() {
    try {
      const next = await unregisterChromeBridgeNative();
      setSnapshot(next);
      setNotice("Removed Chrome Native Messaging host registration.");
    } catch (err) {
      setNotice(`Bridge removal failed: ${String(err)}`);
    }
  }

  async function handleQueueBridgePrep(kind: "journey" | "passengers", journeyId: string) {
    try {
      const next =
        kind === "passengers"
          ? await queueBridgePassengerPrepNative(journeyId)
          : await queueBridgeJourneyPrepNative(journeyId);
      setSnapshot(next);
      setNotice(
        kind === "passengers"
          ? "Queued passenger preparation for Chrome Companion. Click Request Passenger Preparation in the extension popup if needed."
          : "Queued journey preparation for Chrome Companion."
      );
    } catch (err) {
      setNotice(`Failed to queue Chrome preparation: ${String(err)}`);
    }
  }

  async function handleCreateBackup() {
    setBackupBusy(true);
    try {
      const summary = await createDatabaseBackupNative();
      await refresh();
      setNotice(
        `Backup created: ${summary.fileName} (${summary.journeyCount} journeys, ${summary.jobCount} jobs).`
      );
    } catch (err) {
      setNotice(`Backup failed: ${String(err)}`);
    } finally {
      setBackupBusy(false);
    }
  }

  async function handleConfirmRestore() {
    if (!pendingRestore) return;
    const target = pendingRestore;
    setBackupBusy(true);
    try {
      const [summary, nextSnapshot] = await restoreDatabaseBackupNative(target.fileName);
      setSnapshot(nextSnapshot);
      setPendingRestore(null);
      await refresh();
      setNotice(
        summary.dpapiWarning
          ? `Restored ${target.fileName} (safety backup saved). ${summary.dpapiWarning}`
          : `Restored ${target.fileName} (${summary.journeyCount} journeys). Safety backup saved.`
      );
    } catch (err) {
      setNotice(`Restore failed: ${String(err)}`);
    } finally {
      setBackupBusy(false);
    }
  }

  const journeys = snapshot.journeys;
  const jobs = snapshot.jobs;
  const jobByJourney = new Map<string, ScheduleJob>(jobs.map((job) => [job.journeyId, job]));
  const readinessByJourney = new Map(
    snapshot.readinessReports.map((r) => [r.journeyId, r])
  );
  const nextScheduledJob =
    jobs.find(
      (j) =>
        j.status === "scheduled" ||
        j.status === "preparing" ||
        j.status === "browserReady" ||
        j.status === "actionNeeded"
    ) ?? null;
  const priorityJourney =
    (nextScheduledJob ? journeys.find((j) => j.id === nextScheduledJob.journeyId) : undefined) ??
    journeys.find((j) => j.id === selected) ??
    journeys[0] ??
    null;
  const active = priorityJourney;
  const activePreview = active ? computeIstOpeningPreview(active) : null;
  const target = activePreview?.openingDate ?? null;
  const passengerCount = journeys.reduce((n, j) => n + j.passengers.length, 0);
  const readiness = check.filter(Boolean).length;
  const openingLabel = active
    ? active.travelClass === "SL" || active.travelClass === "FC" || active.travelClass === "2S"
      ? "11:00 AM IST · Non-AC"
      : "10:00 AM IST · AC"
    : "—";

  const scheduledCount = jobs.filter(
    (j) =>
      j.status === "scheduled" ||
      j.status === "preparing" ||
      j.status === "browserReady" ||
      j.status === "actionNeeded"
  ).length;
  const activeJob = active ? jobByJourney.get(active.id) : undefined;
  const activeReadiness = active ? readinessByJourney.get(active.id) : undefined;
  const lastPrepActivity =
    snapshot.activityLog.find((a) =>
      [
        "browser_launch_succeeded",
        "preparation_completed",
        "open_url_failed",
        "job_missed",
        "job_cancelled",
        "schedule_armed",
      ].includes(a.action)
    ) ?? null;

  const filteredActivityLog = snapshot.activityLog.filter((entry) => {
    if (logJourneyFilter !== "all" && entry.journeyId !== logJourneyFilter) return false;
    if (logLevelFilter !== "all" && entry.level !== logLevelFilter) return false;
    if (logTypeFilter === "schedules" && !entry.action.startsWith("schedule_")) return false;
    if (
      logTypeFilter === "preparation" &&
      !["preparation_started", "preparation_completed", "browser_launch_succeeded", "manual_irctc_launch"].includes(
        entry.action
      )
    ) {
      return false;
    }
    if (
      logTypeFilter === "failures" &&
      !["open_url_failed", "manual_irctc_launch_failed", "job_missed", "job_cancelled", "notification_failed"].includes(
        entry.action
      ) &&
      entry.level !== "error"
    ) {
      return false;
    }
    if (
      logTypeFilter === "system" &&
      !entry.action.startsWith("startup_") &&
      !entry.action.includes("clock") &&
      !entry.action.includes("sleep") &&
      !["pause_all", "resume_all"].includes(entry.action)
    ) {
      return false;
    }
    return true;
  });

  function openNew() {
    setEditing(null);
    setForm(emptyForm());
    setTrainLookup(null);
    setRouteReport(null);
    setTrainSearchQuery("");
    setTrainSearchResponse(null);
    setTrainSearchError("");
    setModal(true);
  }

  function openEdit(j: Journey) {
    setEditing(j.id);
    setTrainLookup(null);
    setRouteReport(null);
    setTrainSearchQuery("");
    setTrainSearchResponse(null);
    setTrainSearchError("");
    setForm({
      label: j.label,
      trainNumber: j.trainNumber,
      trainName: j.trainName,
      from: j.from,
      to: j.to,
      journeyDate: j.journeyDate,
      originDepartureDate: j.originDepartureDate ?? "",
      originDepartureTime: j.originDepartureTime ?? "",
      boardingStation: j.boardingStation ?? "",
      boardingDate: j.boardingDate ?? "",
      originDateConfirmed: j.originDateConfirmed,
      routeConfirmed: j.routeConfirmed,
      travelClass: j.travelClass,
      passengers: [...j.passengers],
      automaticMode: j.automaticMode,
      leadTimeMinutes: j.leadTimeMinutes,
    });
    setModal(true);
  }

  async function handleSearchTrains() {
    const raw = trainSearchQuery.trim();
    if (!raw) {
      setTrainSearchError("Enter a 5-digit train number, train name, or station code to search.");
      return;
    }
    setTrainSearchLoading(true);
    setTrainSearchError("");
    try {
      const isNumber = /^\d{1,5}$/.test(raw);
      const res = await searchTrainsNative({
        trainNumber: isNumber ? raw : "",
        trainName: isNumber ? "" : raw,
        fromStation: "",
        toStation: "",
      });
      setTrainSearchResponse(res);
    } catch (err) {
      setTrainSearchError(`Train search failed: ${String(err)}`);
    } finally {
      setTrainSearchLoading(false);
    }
  }

  async function handleSelectSearchedTrain(item: TrainSearchResult) {
    setForm((f) => ({
      ...f,
      trainNumber: item.trainNumber,
      trainName: item.trainName,
      from: item.originStation,
      to: item.destinationStation,
    }));
    setRouteReport(null);
    try {
      const res = await lookupTrainNative(item.trainNumber);
      setTrainLookup(res);
      if (res.schedule?.originDepartureTime) {
        setForm((f) => ({
          ...f,
          originDepartureTime: res.schedule?.originDepartureTime ?? f.originDepartureTime,
        }));
      }
      setNotice(
        `Selected ${item.trainNumber} ${item.trainName} (${freshnessLabel(item.freshness, item.isLive)}).`
      );
    } catch (err) {
      setNotice(`Selected ${item.trainNumber}, but route lookup failed: ${String(err)}`);
    }
  }

  async function handleLookupTrain(forceRefresh = false) {
    if (!/^\d{5}$/.test(form.trainNumber.trim())) {
      setNotice("Enter a 5-digit train number before looking up.");
      return;
    }
    try {
      const res = await lookupTrainNative(form.trainNumber.trim(), forceRefresh);
      setTrainLookup(res);
      if (res.schedule) {
        const s = res.schedule;
        setForm((f) => ({
          ...f,
          trainName: s.trainName,
          from: f.from.trim() ? f.from : s.originStation,
          to: f.to.trim() ? f.to : s.destinationStation,
          originDepartureTime: s.originDepartureTime ?? f.originDepartureTime,
        }));
        setNotice(`Loaded ${s.trainNumber} (${res.isLive ? "Live" : "Offline Reference"}).`);
      } else {
        setNotice(res.notice);
      }
    } catch (err) {
      setNotice(`Train lookup failed: ${String(err)}`);
    }
  }

  async function handleValidateRoute() {
    if (
      !/^\d{5}$/.test(form.trainNumber.trim()) ||
      !form.trainName.trim() ||
      !form.from.trim() ||
      !form.to.trim() ||
      !form.journeyDate
    ) {
      setNotice("Complete train number, name, stations, and journey date first.");
      return;
    }
    try {
      const report = await validateJourneyRouteNative(
        normalizeJourney({
          ...form,
          id: editing ?? "preview",
          createdAt: Date.now(),
        })
      );
      setRouteReport(report);
      if (report.status === "providerVerified") {
        setForm((f) => ({ ...f, routeConfirmed: true }));
      }
      setNotice(report.note);
    } catch (err) {
      setRouteReport(null);
      setNotice(String(err));
    }
  }

  function addPassenger() {
    if (form.passengers.length >= 4) {
      setNotice("Maximum 4 passengers are allowed per Tatkal PNR.");
      return;
    }
    setForm((f) => ({
      ...f,
      passengers: [
        ...f.passengers,
        { id: uid(), name: "", age: 18, gender: "Male", berth: "No preference" },
      ],
    }));
  }

  function updatePassenger(id: string, patch: Partial<Passenger>) {
    setForm((f) => ({
      ...f,
      passengers: f.passengers.map((p) => (p.id === id ? { ...p, ...patch } : p)),
    }));
  }

  function removePassenger(id: string) {
    setForm((f) => ({ ...f, passengers: f.passengers.filter((p) => p.id !== id) }));
  }

  async function saveForm() {
    if (
      !/^\d{5}$/.test(form.trainNumber.trim()) ||
      !form.trainName.trim() ||
      !form.from.trim() ||
      !form.to.trim() ||
      !form.journeyDate
    ) {
      setNotice("Enter a valid 5-digit train number and all required journey fields.");
      return;
    }
    if (form.from.trim().toUpperCase() === form.to.trim().toUpperCase()) {
      setNotice("From and To stations must be different.");
      return;
    }
    if (
      form.boardingStation?.trim() &&
      form.boardingStation.trim().toUpperCase() === form.to.trim().toUpperCase()
    ) {
      setNotice("Boarding station cannot be the destination station.");
      return;
    }
    if (
      form.originDepartureDate?.trim() &&
      form.boardingDate?.trim() &&
      form.boardingDate.trim() < form.originDepartureDate.trim()
    ) {
      setNotice("Boarding date cannot precede the train's originating departure date.");
      return;
    }
    if (form.passengers.length > 4) {
      setNotice("Maximum 4 passengers are allowed per Tatkal PNR.");
      return;
    }
    if (form.passengers.some((p) => !p.name.trim() || p.age < 1 || p.age > 120)) {
      setNotice("Check passenger names and ages.");
      return;
    }
    if (form.automaticMode && UNSUPPORTED_TATKAL_CLASSES.has(form.travelClass)) {
      setNotice(`Ordinary Tatkal booking is not supported for class ${form.travelClass}.`);
      return;
    }
    if (
      form.automaticMode &&
      (!form.originDepartureDate?.trim() || !form.originDateConfirmed)
    ) {
      setNotice("Enter and confirm the originating departure date before enabling Automatic Mode.");
      return;
    }
    if (form.automaticMode && !form.routeConfirmed) {
      setNotice("Verify or manually confirm the train route before enabling Automatic Mode.");
      return;
    }

    const existing = editing ? journeys.find((j) => j.id === editing) : undefined;
    const payload = normalizeJourney({
      ...form,
      id: editing ?? uid(),
      originDepartureDate: form.originDepartureDate?.trim() || null,
      originDepartureTime: form.originDepartureTime?.trim() || null,
      boardingStation: form.boardingStation?.trim() || null,
      boardingDate: form.boardingDate?.trim() || null,
      createdAt: existing?.createdAt ?? Date.now(),
    });

    try {
      const next = await saveJourneyNative(payload);
      setSnapshot(next);
      setSelected(payload.id);
      setModal(false);
      setNotice(
        payload.automaticMode
          ? "Journey & automatic schedule saved."
          : "Journey saved on this device."
      );
    } catch (err) {
      setNotice(String(err));
    }
  }

  async function deleteJourney(id: string) {
    try {
      const next = await deleteJourneyNative(id);
      setSnapshot(next);
      if (selected === id) {
        setSelected(next.journeys[0]?.id ?? null);
      }
      setNotice("Journey deleted.");
    } catch (err) {
      setNotice(String(err));
    }
  }

  async function toggleAutomaticMode(j: Journey) {
    if (!j.automaticMode) {
      if (UNSUPPORTED_TATKAL_CLASSES.has(j.travelClass)) {
        setNotice(`Ordinary Tatkal booking is not supported for class ${j.travelClass}.`);
        return;
      }
      if (!j.originDepartureDate?.trim() || !j.originDateConfirmed) {
        setNotice("Confirm the originating departure date first before enabling Automatic Mode.");
        openEdit(j);
        return;
      }
      if (!j.routeConfirmed) {
        setNotice("Verify or manually confirm the train route before enabling Automatic Mode.");
        openEdit(j);
        return;
      }
    }
    try {
      const updated = normalizeJourney({ ...j, automaticMode: !j.automaticMode });
      const next = await saveJourneyNative(updated);
      setSnapshot(next);
      setNotice(
        updated.automaticMode
          ? `Automatic mode enabled for ${j.trainNumber}.`
          : `Automatic mode disabled for ${j.trainNumber}.`
      );
    } catch (err) {
      setNotice(String(err));
    }
  }

  async function togglePauseAll() {
    try {
      const next = await setSchedulerPausedNative(!snapshot.paused);
      setSnapshot(next);
      setNotice(next.paused ? "All automations paused." : "Automations resumed.");
    } catch (err) {
      setNotice(String(err));
    }
  }

  async function cancelJob(jobId: string) {
    try {
      const next = await cancelScheduleJobNative(jobId);
      setSnapshot(next);
      setNotice("Scheduled job cancelled.");
    } catch (err) {
      setNotice(String(err));
    }
  }

  async function completeJob(jobId: string) {
    if (
      !confirm(
        "Mark preparation as finished?\n\nThis only closes TatkalX's preparation reminder — it does NOT confirm an IRCTC ticket booking or payment."
      )
    ) {
      return;
    }
    try {
      const next = await completeScheduleJobNative(jobId);
      setSnapshot(next);
      setNotice("Preparation workflow marked as finished.");
    } catch (err) {
      setNotice(String(err));
    }
  }

  async function runLatePrep(jobId: string) {
    try {
      const next = await runLatePreparationNative(jobId);
      setSnapshot(next);
      setNotice("Late preparation triggered.");
    } catch (err) {
      setNotice(String(err));
    }
  }

  async function toggleAutostart() {
    try {
      const enabled = await setAutostartEnabledNative(!snapshot.autostartEnabled);
      setSnapshot((s) => ({ ...s, autostartEnabled: enabled }));
      setNotice(enabled ? "Windows startup enabled." : "Windows startup disabled.");
    } catch (err) {
      setNotice(`Startup setting error: ${String(err)}`);
    }
  }

  async function duplicateJourney(id: string) {
    try {
      const next = await duplicateJourneyNative(id);
      setSnapshot(next);
      setNotice("Journey duplicated as an unarmed draft.");
    } catch (err) {
      setNotice(String(err));
    }
  }

  async function updateSettings(patch: Partial<AutomationSnapshot["settings"]>) {
    try {
      const next = await updateAppSettingsNative({
        notificationsEnabled: patch.notificationsEnabled ?? snapshot.settings.notificationsEnabled,
        closeToTray: patch.closeToTray ?? snapshot.settings.closeToTray,
        startMinimized: patch.startMinimized ?? snapshot.settings.startMinimized,
      });
      setSnapshot(next);
      setNotice("Application settings saved.");
    } catch (err) {
      setNotice(String(err));
    }
  }

  async function handleOpenIrctc() {
    try {
      await openOfficialIrctcNowNative();
      setNotice("Opened official IRCTC train-search page.");
      await refresh();
    } catch (err) {
      setNotice(String(err));
      await refresh();
    }
  }

  function copy(text: string) {
    navigator.clipboard
      ?.writeText(text)
      .then(() => setNotice("Copied to clipboard."))
      .catch(() => setNotice("Clipboard access unavailable."));
  }

  const modalPreview = form.journeyDate
    ? computeIstOpeningPreview(
        normalizeJourney({
          ...form,
          id: editing ?? "preview",
          trainNumber: form.trainNumber || "00000",
          trainName: form.trainName || "Train",
          from: form.from || "SRC",
          to: form.to || "DST",
          createdAt: Date.now(),
        })
      )
    : null;

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <div className="brand">
          <div className="brand-mark">T</div>
          <div>
            <b>
              TATKAL<span>X</span>
            </b>
            <small>JOURNEY COMPANION</small>
          </div>
        </div>
        <div className="workspace-label">WORKSPACE</div>
        <nav>
          {(
            [
              ["overview", "◫", "Overview"],
              ["journeys", "↗", "My journeys"],
              ["automation", "⚡", "Automation"],
              ["copilot", "◈", "Booking Copilot"],
              ["passengers", "♙", "Passengers"],
              ["readiness", "◷", "Readiness"],
            ] as const
          ).map(([id, icon, label]) => (
            <button
              key={id}
              className={`nav-item ${tab === id ? "active" : ""}`}
              onClick={() => setTab(id)}
            >
              <span>{icon}</span>
              {label}
              {id === "journeys" && <i>{journeys.length}</i>}
              {id === "automation" && scheduledCount > 0 && <i>{scheduledCount}</i>}
            </button>
          ))}
        </nav>
        <div className="sidebar-bottom">
          <div className="safe-card">
            <div className="safe-icon">⌑</div>
            <b>Your data stays local</b>
            <p>{snapshot.protectionMode}</p>
          </div>
          <div className="version">
            TATKALX · EARLY ACCESS <span>v0.1.0</span>
          </div>
        </div>
      </aside>

      <main className="main">
        <header className="topbar">
          <div className="crumb">
            Workspace <span>/</span> {tab[0].toUpperCase() + tab.slice(1)}
          </div>
          <div className="top-actions">
            <div className="status-pill">
              <span className={`green-dot ${snapshot.paused ? "paused" : ""}`} />
              {snapshot.paused
                ? "Automation paused"
                : scheduledCount > 0
                  ? `${scheduledCount} schedule${scheduledCount === 1 ? "" : "s"} active`
                  : "Local app ready"}
            </div>
            {isTauriRuntime() && (
              <div className="window-controls">
                <button className="ghost-btn" onClick={() => void hideMainWindowNative()}>
                  Hide
                </button>
                <button className="ghost-btn danger" onClick={() => void quitAppNative()}>
                  Quit
                </button>
              </div>
            )}
            <div className="avatar">R</div>
          </div>
        </header>

        <div className="content">
          <div className="page-heading">
            <div>
              <div className="eyebrow">YOUR RAIL JOURNEY, PREPARED</div>
              <h1>
                {tab === "overview"
                  ? "Good morning."
                  : tab === "journeys"
                    ? "Your journeys"
                    : tab === "automation"
                      ? "Automation scheduler"
                      : tab === "passengers"
                        ? "Passenger profiles"
                        : "Booking readiness"}
              </h1>
              <p>
                {tab === "overview"
                  ? "Everything you need, organised before the booking window opens."
                  : tab === "journeys"
                    ? "Manage saved journeys and booking preferences."
                    : tab === "automation"
                      ? "Native Rust scheduler in IST. Login, CAPTCHA, OTP, and payment remain yours."
                      : tab === "passengers"
                        ? "Passenger details saved across your journey presets."
                        : "A quick check to make sure you're ready when booking opens."}
              </p>
            </div>
            {tab !== "passengers" && tab !== "automation" && (
              <button className="primary-btn" onClick={openNew}>
                ＋ <span>New journey</span>
              </button>
            )}
            {tab === "automation" && (
              <div className="automation-head-actions">
                <button
                  className={snapshot.paused ? "primary-btn" : "secondary-btn"}
                  onClick={() => void togglePauseAll()}
                >
                  {snapshot.paused ? "▶ Resume All" : "⏸ Pause All"}
                </button>
                <button
                  className="secondary-btn"
                  onClick={() => void handleOpenIrctc()}
                >
                  Open IRCTC ↗
                </button>
              </div>
            )}
          </div>

          {tab === "overview" && (
            <>
              <section className="hero-card">
                <div className="hero-glow" />
                <div className="hero-copy">
                  <div className="hero-tag">
                    <span className="pulse-dot" /> NEXT BOOKING WINDOW ·{" "}
                    {activePreview
                      ? activePreview.precision === "confirmed"
                        ? "CONFIRMED IST"
                        : "ESTIMATED IST"
                      : "IST"}
                  </div>
                  <h2>{active ? countdown(target, now) : "Your next journey starts here"}</h2>
                  <p>
                    {active && activePreview
                      ? `Opens ${activePreview.openingTimeIstLabel} (${openingLabel}) · Source date: ${fmtDate(activePreview.sourceDate)}`
                      : "Create a journey preset to see its Tatkal opening countdown."}
                  </p>
                  <div className="hero-meta">
                    <span>◷ {active?.travelClass ?? "No class selected"}</span>
                    <span>⌁ {active ? `${active.from} → ${active.to}` : "No route selected"}</span>
                    {active && (
                      <span>
                        ⚡{" "}
                        {activeJob
                          ? statusLabel(activeJob.status)
                          : active.automaticMode
                            ? `Auto (${active.leadTimeMinutes}m lead)`
                            : "Manual"}
                      </span>
                    )}
                    {active?.boardingStation && (
                      <span>▣ Boarding: {active.boardingStation}</span>
                    )}
                  </div>
                </div>
                <div className="hero-orbit">
                  <div className="orbit-ring" />
                  <div className="train-glyph">➜</div>
                  <small>{activeJob ? statusLabel(activeJob.status).toUpperCase() : "BE READY"}</small>
                </div>
              </section>

              <section className="guided-action-bar">
                <div className="guided-copy">
                  <small>RECOMMENDED NEXT STEP</small>
                  <strong>
                    {!active
                      ? "Create a journey preset to begin preparing."
                      : !snapshot.browserReadiness.ready
                        ? "Resolve default browser readiness before automatic launch."
                        : activeJob?.status === "actionNeeded" || activeJob?.status === "browserReady"
                          ? "IRCTC is open — complete login, CAPTCHA, and payment manually."
                          : activeJob?.status === "missed" || activeJob?.status === "failed"
                            ? "Review the missed/failed schedule in Automation."
                            : activeReadiness && !activeReadiness.isReady
                              ? activeReadiness.blockingReasons[0]
                              : snapshot.paused
                                ? "Automation is paused — resume to allow scheduled triggers."
                                : !active.automaticMode
                                  ? "Journey is ready — enable Automatic Mode to arm preparation."
                                  : `Armed for ${activePreview?.triggerTimeIstLabel ?? "opening window"}. Keep TatkalX running.`}
                  </strong>
                </div>
                <div className="guided-cta">
                  {!active ? (
                    <button className="primary-btn" onClick={openNew}>
                      ＋ Create journey
                    </button>
                  ) : activeJob?.status === "actionNeeded" || activeJob?.status === "browserReady" ? (
                    <>
                      <button className="primary-btn" onClick={() => void completeJob(activeJob.id)}>
                        Mark Prep Done
                      </button>
                      <button className="secondary-btn" onClick={() => void handleOpenIrctc()}>
                        Open IRCTC ↗
                      </button>
                    </>
                  ) : activeJob?.status === "missed" || activeJob?.status === "failed" ? (
                    <button className="primary-btn" onClick={() => setTab("automation")}>
                      Review in Automation
                    </button>
                  ) : activeReadiness && !activeReadiness.isReady ? (
                    <button className="primary-btn" onClick={() => openEdit(active)}>
                      Fix Journey Details
                    </button>
                  ) : snapshot.paused ? (
                    <button className="primary-btn" onClick={() => void togglePauseAll()}>
                      ▶ Resume Automation
                    </button>
                  ) : !active.automaticMode ? (
                    <button className="primary-btn" onClick={() => void toggleAutomaticMode(active)}>
                      Enable Automatic Mode
                    </button>
                  ) : (
                    <button className="secondary-btn" onClick={() => void handleOpenIrctc()}>
                      Open IRCTC ↗
                    </button>
                  )}
                </div>
              </section>

              <section className="stats-grid">
                <Stat
                  label="SAVED JOURNEYS"
                  value={String(journeys.length).padStart(2, "0")}
                  icon="↗"
                  note="Your travel presets"
                />
                <Stat
                  label="PASSENGER PROFILES"
                  value={String(passengerCount).padStart(2, "0")}
                  icon="♙"
                  note="Across all journeys"
                />
                <Stat
                  label="BOOKING CHECKLIST"
                  value={`${readiness}/4`}
                  icon="✓"
                  note="Readiness items checked"
                />
              </section>

              <section className="dashboard-ops">
                <div className="ops-card">
                  <small>AUTOMATION & BROWSER</small>
                  <strong>
                    {snapshot.paused
                      ? "Paused"
                      : scheduledCount > 0
                        ? `${scheduledCount} Active`
                        : "Idle"}
                    {" · "}
                    {snapshot.browserReadiness.ready ? "Browser Ready" : "Browser Unavailable"}
                  </strong>
                  <p>{snapshot.browserReadiness.detail}</p>
                  <div className="ops-actions">
                    <button className="secondary-btn" onClick={() => void togglePauseAll()}>
                      {snapshot.paused ? "▶ Resume" : "⏸ Pause"}
                    </button>
                    <button className="secondary-btn" onClick={() => void handleOpenIrctc()}>
                      Open IRCTC ↗
                    </button>
                    {nextScheduledJob && (
                      <button
                        className="danger-btn"
                        onClick={() => void cancelJob(nextScheduledJob.id)}
                      >
                        Cancel Next
                      </button>
                    )}
                  </div>
                </div>

                <div className="ops-card">
                  <small>JOURNEY READINESS & LAST PREP</small>
                  <strong>
                    {activeReadiness
                      ? activeReadiness.isReady
                        ? "Ready for Automatic Mode"
                        : `${activeReadiness.blockingReasons.length} blocker(s)`
                      : "No journey selected"}
                  </strong>
                  <p>
                    {activeReadiness && !activeReadiness.isReady
                      ? activeReadiness.blockingReasons[0]
                      : lastPrepActivity
                        ? `Last: ${lastPrepActivity.action} (${fmtIstIso(lastPrepActivity.timestampIst)})`
                        : "No preparation events recorded yet."}
                  </p>
                  <div className="ops-actions">
                    <button className="text-btn" onClick={() => setTab("automation")}>
                      View scheduler & log ↗
                    </button>
                  </div>
                </div>
              </section>

              <section className="provider-status-card" aria-label="Database backup and recovery">
                <div className="provider-head">
                  <div>
                    <b>Database Backup &amp; Recovery</b>
                    <p className="calc-note">
                      Creates a validated SQLite online backup without exporting plaintext passenger
                      data. Passenger payloads stay encrypted with Windows DPAPI for your current
                      Windows user account — backups cannot decrypt passengers under a different
                      Windows account.
                    </p>
                  </div>
                  {isTauriRuntime() && (
                    <button
                      type="button"
                      className="secondary-btn"
                      disabled={backupBusy}
                      onClick={() => void handleCreateBackup()}
                    >
                      {backupBusy ? "Working…" : "Create Backup"}
                    </button>
                  )}
                </div>
                {!isTauriRuntime() ? (
                  <p className="calc-note">
                    Database backup &amp; restore is available in the Tauri Windows desktop app.
                  </p>
                ) : backups.length === 0 ? (
                  <p className="calc-note">No local SQLite backups created yet.</p>
                ) : (
                  <div className="backup-list">
                    {backups.map((b) => (
                      <div key={b.fileName} className="backup-row">
                        <div className="backup-meta">
                          <b>{b.fileName}</b>
                          <span>
                            v{b.schemaVersion} · {b.journeyCount} journeys · {b.jobCount} jobs ·{" "}
                            {(b.sizeBytes / 1024).toFixed(1)} KB
                          </span>
                          {b.dpapiWarning && <small className="unverified-tag">{b.dpapiWarning}</small>}
                        </div>
                        <div className="backup-actions">
                          <span
                            className={`precision-badge ${b.dpapiCompatible ? "confirmed" : "estimated"}`}
                          >
                            {b.dpapiCompatible ? "DPAPI Compatible" : "DPAPI Warning"}
                          </span>
                          <button
                            type="button"
                            className="secondary-btn"
                            disabled={backupBusy}
                            onClick={() => setPendingRestore(b)}
                          >
                            Restore
                          </button>
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </section>

              <div className="section-row">
                <div>
                  <h3>Priority journey</h3>
                  <p>Your next planned Tatkal booking</p>
                </div>
                <button className="text-btn" onClick={() => setTab("journeys")}>
                  View all journeys ↗
                </button>
              </div>
              {active ? (
                <JourneyCard
                  journey={active}
                  job={jobByJourney.get(active.id)}
                  readiness={readinessByJourney.get(active.id)}
                  isNext={nextScheduledJob?.journeyId === active.id}
                  onEdit={() => openEdit(active)}
                  onDuplicate={() => void duplicateJourney(active.id)}
                  onDelete={() => void deleteJourney(active.id)}
                  onCopy={copy}
                  onToggleAuto={() => void toggleAutomaticMode(active)}
                />
              ) : (
                <div className="empty-card">
                  <div className="empty-icon">＋</div>
                  <h3>No journeys saved yet</h3>
                  <p>Add your first journey to start preparing.</p>
                  <button className="primary-btn" onClick={openNew}>
                    Create journey
                  </button>
                </div>
              )}

              <div className="section-row checklist-head">
                <div>
                  <h3>Pre-booking checklist</h3>
                  <p>Small checks that prevent avoidable mistakes</p>
                </div>
                <span className="count-label">{readiness} OF 4 COMPLETE</span>
              </div>
              <div className="checklist">
                {[
                  "Journey details verified",
                  "Passenger names and ages checked",
                  "IRCTC account access ready",
                  "UPI app available and working",
                ].map((x, i) => (
                  <label className="check-row" key={x}>
                    <input
                      type="checkbox"
                      checked={check[i]}
                      onChange={(e) =>
                        setCheck((a) => a.map((v, k) => (k === i ? e.target.checked : v)))
                      }
                    />
                    <span className="fake-check">{check[i] ? "✓" : ""}</span>
                    <span>{x}</span>
                    <small>{i < 2 ? "JOURNEY" : "BOOKING"}</small>
                  </label>
                ))}
              </div>
            </>
          )}

          {tab === "journeys" && (
            <div className="journey-list">
              {journeys.length ? (
                journeys.map((j) => (
                  <JourneyCard
                    key={j.id}
                    journey={j}
                    job={jobByJourney.get(j.id)}
                    readiness={readinessByJourney.get(j.id)}
                    isNext={nextScheduledJob?.journeyId === j.id}
                    onEdit={() => openEdit(j)}
                    onDuplicate={() => void duplicateJourney(j.id)}
                    onDelete={() => void deleteJourney(j.id)}
                    onCopy={copy}
                    onToggleAuto={() => void toggleAutomaticMode(j)}
                  />
                ))
              ) : (
                <div className="empty-card">
                  <h3>No saved journeys</h3>
                  <p>Create a reusable journey preset.</p>
                  <button className="primary-btn" onClick={openNew}>
                    ＋ New journey
                  </button>
                </div>
              )}
            </div>
          )}

          {tab === "automation" && (
            <div className="automation-wrap">
              <section className="master-card">
                <div>
                  <div className="eyebrow">MASTER SCHEDULER</div>
                  <h3>
                    {snapshot.paused
                      ? "Paused — no jobs will trigger"
                      : scheduledCount > 0
                        ? `Active — ${scheduledCount} job${scheduledCount === 1 ? "" : "s"} armed`
                        : "Idle — enable Automatic Mode on a journey"}
                  </h3>
                  <p>
                    Runs in native Rust (`Asia/Kolkata`). At trigger time, TatkalX notifies you,
                    brings this window forward, and opens{" "}
                    <code>irctc.co.in/nget/train-search</code>.
                  </p>
                </div>
                <div className="settings-grid">
                  <label className="autostart-toggle">
                    <input
                      type="checkbox"
                      checked={snapshot.settings.notificationsEnabled}
                      onChange={(e) =>
                        void updateSettings({ notificationsEnabled: e.target.checked })
                      }
                    />
                    <span>Desktop notifications</span>
                  </label>
                  <label className="autostart-toggle">
                    <input
                      type="checkbox"
                      checked={snapshot.settings.closeToTray}
                      onChange={(e) => void updateSettings({ closeToTray: e.target.checked })}
                    />
                    <span>Hide to tray on close</span>
                  </label>
                  {isTauriRuntime() && (
                    <>
                      <label className="autostart-toggle">
                        <input
                          type="checkbox"
                          checked={snapshot.settings.startMinimized}
                          onChange={(e) =>
                            void updateSettings({ startMinimized: e.target.checked })
                          }
                        />
                        <span>Start minimized to tray</span>
                      </label>
                      <label className="autostart-toggle">
                        <input
                          type="checkbox"
                          checked={snapshot.autostartEnabled}
                          onChange={() => void toggleAutostart()}
                        />
                        <span>Launch on Windows login</span>
                      </label>
                    </>
                  )}
                </div>
              </section>

              <div className="uncertainty-banner">
                <b>Reliability notice:</b> Windows sleep, shutdown, hibernation, network loss, or
                quitting TatkalX will prevent a scheduled trigger. Closing the window hides it to
                the system tray while schedules are active; use <b>Quit</b> to exit completely.
              </div>

              <section className="provider-status-card">
                <div className="provider-head">
                  <div>
                    <b>Railway Data Provider: {snapshot.providerMetadata.providerName}</b>
                    <p className="calc-note">{snapshot.providerMetadata.statusNote}</p>
                  </div>
                  <span
                    className={`precision-badge ${snapshot.providerMetadata.isLive ? "confirmed" : "estimated"}`}
                  >
                    {snapshot.providerMetadata.isLive ? "Live Provider" : "Offline Reference"}
                  </span>
                </div>
                <div className="capability-row">
                  <span className="cap-chip">
                    Station search: {snapshot.providerMetadata.capabilities.supportsStationSearch ? "Available" : "Unavailable"}
                  </span>
                  <span className="cap-chip">
                    Train routes: {snapshot.providerMetadata.capabilities.supportsTrainRoutes ? "Reference / Cached" : "Unavailable"}
                  </span>
                  <span className="cap-chip">
                    Health: {snapshot.providerMetadata.healthStatus}
                  </span>
                  <span className="cap-chip">
                    External key:{" "}
                    {snapshot.providerMetadata.credentialsConfigured
                      ? "Configured"
                      : "Not configured"}
                  </span>
                  <span className="cap-chip cap-unavailable">
                    Running status: {snapshot.providerMetadata.capabilities.supportsRunningStatus ? "Available" : "Unavailable (No CRIS API)"}
                  </span>
                  <span className="cap-chip cap-unavailable">
                    Tatkal seat availability: {snapshot.providerMetadata.capabilities.supportsSeatAvailability ? "Available" : "Unavailable (User checks IRCTC)"}
                  </span>
                </div>
              </section>

              <section className="provider-status-card" aria-label="Database backup and recovery">
                <div className="provider-head">
                  <div>
                    <b>Database Backup &amp; Recovery</b>
                    <p className="calc-note">
                      Creates a validated SQLite online backup without exporting plaintext passenger
                      data. Passenger payloads stay encrypted with Windows DPAPI for your current
                      Windows user account — backups cannot decrypt passengers under a different
                      Windows account.
                    </p>
                  </div>
                  {isTauriRuntime() && (
                    <button
                      type="button"
                      className="secondary-btn"
                      disabled={backupBusy}
                      onClick={() => void handleCreateBackup()}
                    >
                      {backupBusy ? "Working…" : "Create Backup"}
                    </button>
                  )}
                </div>
                {!isTauriRuntime() ? (
                  <p className="calc-note">
                    Database backup &amp; restore is available in the Tauri Windows desktop app.
                  </p>
                ) : backups.length === 0 ? (
                  <p className="calc-note">No local SQLite backups created yet.</p>
                ) : (
                  <div className="backup-list">
                    {backups.map((b) => (
                      <div key={b.fileName} className="backup-row">
                        <div className="backup-meta">
                          <b>{b.fileName}</b>
                          <span>
                            v{b.schemaVersion} · {b.journeyCount} journeys · {b.jobCount} jobs ·{" "}
                            {(b.sizeBytes / 1024).toFixed(1)} KB
                          </span>
                          {b.dpapiWarning && <small className="unverified-tag">{b.dpapiWarning}</small>}
                        </div>
                        <div className="backup-actions">
                          <span
                            className={`precision-badge ${b.dpapiCompatible ? "confirmed" : "estimated"}`}
                          >
                            {b.dpapiCompatible ? "DPAPI Compatible" : "DPAPI Warning"}
                          </span>
                          <button
                            type="button"
                            className="secondary-btn"
                            disabled={backupBusy}
                            onClick={() => setPendingRestore(b)}
                          >
                            Restore
                          </button>
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </section>

              <div className="section-row">
                <div>
                  <h3>Scheduled journeys</h3>
                  <p>IST opening time, source date, and confirmation status</p>
                </div>
                <button className="text-btn" onClick={openNew}>
                  ＋ New journey
                </button>
              </div>

              {journeys.length === 0 ? (
                <div className="empty-card">
                  <h3>No journeys configured</h3>
                  <p>Create a journey and enable Automatic Mode to arm the scheduler.</p>
                  <button className="primary-btn" onClick={openNew}>
                    Create journey
                  </button>
                </div>
              ) : (
                <div className="schedule-grid">
                  {journeys.map((j) => {
                    const job = jobByJourney.get(j.id);
                    const status: ScheduleStatus = job?.status ?? (j.automaticMode ? "scheduled" : "disabled");
                    const precision = job?.precision ?? "estimated";
                    return (
                      <div className="schedule-card" key={j.id}>
                        <div className="schedule-card-head">
                          <div>
                            <b>
                              #{j.trainNumber} · {j.trainName}
                            </b>
                            <small>
                              {j.from} → {j.to} · {j.travelClass} · Lead {j.leadTimeMinutes}m
                            </small>
                          </div>
                          <div className="badge-row">
                            <span className={`precision-badge ${precision}`}>
                              {precision === "confirmed" ? "Confirmed" : "Estimated"}
                            </span>
                            <span className={`status-badge ${status}`}>{statusLabel(status)}</span>
                          </div>
                        </div>

                        <div className="schedule-times">
                          <div>
                            <small>TRIGGER TIME (IST)</small>
                            <strong>{job ? fmtIstIso(job.triggerTimeIst) : "—"}</strong>
                          </div>
                          <div>
                            <small>TATKAL OPENING (IST)</small>
                            <strong>{job ? fmtIstIso(job.openingTimeIst) : "—"}</strong>
                          </div>
                          <div>
                            <small>SOURCE DATE USED</small>
                            <strong>{job ? fmtDate(job.sourceDate) : fmtDate(j.journeyDate)}</strong>
                          </div>
                        </div>

                        {job?.calculationNote && (
                          <p className="calc-note">{job.calculationNote}</p>
                        )}
                        {job?.lastError && (
                          <p className="error-note">Reason: {job.lastError}</p>
                        )}

                        <div className="schedule-actions">
                          <button
                            className="secondary-btn"
                            onClick={() => void toggleAutomaticMode(j)}
                          >
                            {j.automaticMode ? "Disable Auto" : "Enable Auto"}
                          </button>
                          <button className="secondary-btn" onClick={() => openEdit(j)}>
                            Edit
                          </button>
                          {job &&
                            (status === "scheduled" ||
                              status === "preparing" ||
                              status === "browserReady" ||
                              status === "actionNeeded") && (
                              <button
                                className="danger-btn"
                                onClick={() => void cancelJob(job.id)}
                              >
                                Emergency Cancel
                              </button>
                            )}
                          {job && status === "actionNeeded" && (
                            <button
                              className="primary-btn"
                              onClick={() => void completeJob(job.id)}
                            >
                              Mark Prep Done
                            </button>
                          )}
                          {job && (status === "missed" || status === "failed") && (
                            <button
                              className="primary-btn"
                              onClick={() => void runLatePrep(job.id)}
                            >
                              Run Late Preparation
                            </button>
                          )}
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}

              <div className="section-row checklist-head">
                <div>
                  <h3>Activity log</h3>
                  <p>Durable audit trail of scheduler actions, skips, and errors (no passenger PII)</p>
                </div>
                <span className="count-label">{filteredActivityLog.length} EVENTS</span>
              </div>
              <div className="log-filters">
                <select
                  aria-label="Filter by journey"
                  value={logJourneyFilter}
                  onChange={(e) => setLogJourneyFilter(e.target.value)}
                >
                  <option value="all">All journeys</option>
                  {journeys.map((j) => (
                    <option key={j.id} value={j.id}>
                      #{j.trainNumber} {j.from}→{j.to}
                    </option>
                  ))}
                </select>
                <select
                  aria-label="Filter by status level"
                  value={logLevelFilter}
                  onChange={(e) => setLogLevelFilter(e.target.value)}
                >
                  <option value="all">All statuses</option>
                  <option value="success">Success</option>
                  <option value="info">Info</option>
                  <option value="warning">Warning</option>
                  <option value="error">Error</option>
                </select>
                <select
                  aria-label="Filter by event type"
                  value={logTypeFilter}
                  onChange={(e) => setLogTypeFilter(e.target.value)}
                >
                  <option value="all">All event types</option>
                  <option value="schedules">Schedules</option>
                  <option value="preparation">Preparation &amp; Browser</option>
                  <option value="failures">Missed &amp; Errors</option>
                  <option value="system">System &amp; Recovery</option>
                </select>
              </div>
              <div className="activity-list">
                {filteredActivityLog.length === 0 ? (
                  <div className="activity-empty">
                    No matching scheduler events recorded.
                  </div>
                ) : (
                  filteredActivityLog.map((entry) => (
                    <div className={`activity-row ${entry.level}`} key={entry.id}>
                      <span className={`level-dot ${entry.level}`} />
                      <div className="activity-body">
                        <div className="activity-top">
                          <b>
                            {entry.action}
                            {entry.stateTransition ? ` · ${entry.stateTransition}` : ""}
                          </b>
                          <small>{fmtIstIso(entry.timestampIst)}</small>
                        </div>
                        <p>{entry.message}</p>
                      </div>
                    </div>
                  ))
                )}
              </div>
            </div>
          )}

          {tab === "passengers" && (
            <div className="profile-grid">
              {journeys.flatMap((j) =>
                j.passengers.map((p) => (
                  <div className="profile-card" key={`${j.id}-${p.id}`}>
                    <div className="profile-avatar">
                      {p.name.slice(0, 1).toUpperCase() || "?"}
                    </div>
                    <div className="profile-name">{p.name || "Unnamed passenger"}</div>
                    <div className="muted">
                      {p.age} years · {p.gender} · {p.berth || "No preference"}
                    </div>
                    <div className="profile-route">
                      #{j.trainNumber} · {j.from} → {j.to} ({j.passengers.length}/4 PNR limit)
                    </div>
                    <button className="text-btn" onClick={() => openEdit(j)}>
                      Edit journey ↗
                    </button>
                  </div>
                ))
              )}
              {!passengerCount && (
                <div className="empty-card">
                  <h3>No passenger profiles yet</h3>
                  <p>Add passengers inside a saved journey.</p>
                  <button className="primary-btn" onClick={openNew}>
                    Create journey
                  </button>
                </div>
              )}
            </div>
          )}

          {tab === "readiness" && (
            <>
              <div className="readiness-panel">
                <div>
                  <div className="eyebrow">PERSONAL READINESS</div>
                  <h2>{readiness === 4 ? "You're prepared." : "Get booking-ready."}</h2>
                  <p>
                    Complete these checks before the official booking window. This checklist does
                    not log in or interact with IRCTC.
                  </p>
                </div>
                <div className="readiness-score">
                  {Math.round((readiness / 4) * 100)}
                  <small>%</small>
                </div>
              </div>
              <div className="checklist large">
                {[
                  "Journey details verified",
                  "Passenger names and ages checked",
                  "IRCTC account access ready",
                  "UPI app available and working",
                ].map((x, i) => (
                  <label className="check-row" key={x}>
                    <input
                      type="checkbox"
                      checked={check[i]}
                      onChange={(e) =>
                        setCheck((a) => a.map((v, k) => (k === i ? e.target.checked : v)))
                      }
                    />
                    <span className="fake-check">{check[i] ? "✓" : ""}</span>
                    <span>{x}</span>
                    <small>{check[i] ? "COMPLETE" : "PENDING"}</small>
                  </label>
                ))}
              </div>
              <div className="info-note">
                <b>About booking times</b>
                <p>
                  Standard Tatkal opening is generally 10:00 AM IST for AC classes and 11:00 AM IST
                  for non-AC classes, one day before the train's originating-station departure date.
                  Confirm the current IRCTC rules and train-specific date before relying on the
                  countdown.
                </p>
              </div>
            </>
          )}

          {tab === "copilot" && (
            <div className="automation-wrap">
              <section className="master-card">
                <div>
                  <div className="eyebrow">DESKTOP BOOKING COPILOT</div>
                  <h3>Existing Chrome &amp; Guided Booking Preparation</h3>
                  <p>{copilotMessage}</p>
                </div>
                <div className="backup-actions">
                  <span className={`precision-badge ${copilotStepStatus === "completed" ? "confirmed" : "estimated"}`}>
                    {copilotStepStatus === "ready"
                      ? "Ready"
                      : copilotStepStatus === "inProgress"
                        ? "In Progress"
                        : copilotStepStatus === "waitingForYou"
                          ? "Waiting for You"
                          : copilotStepStatus === "attentionRequired"
                            ? "Attention Required"
                            : copilotStepStatus === "completed"
                              ? "Completed"
                              : "Failed"}
                  </span>
                </div>
              </section>

              <section className="provider-status-card" aria-label="Chrome and browser status">
                <div className="provider-head">
                  <div>
                    <b>Google Chrome Integration</b>
                    <p className="calc-note">{snapshot.chromeStatus.detail}</p>
                  </div>
                  <div className="backup-actions">
                    <button
                      type="button"
                      className="primary-btn"
                      onClick={() => void handleOpenInChrome()}
                    >
                      Open IRCTC in Chrome
                    </button>
                    <button
                      type="button"
                      className="secondary-btn"
                      onClick={() => void openOfficialIrctcNowNative()}
                    >
                      Default Browser Fallback
                    </button>
                  </div>
                </div>
                <div className="capability-row">
                  <span className="cap-chip">
                    Chrome installed: {snapshot.chromeStatus.installed ? "Yes" : "No"}
                  </span>
                  <span className="cap-chip">
                    Chrome running: {snapshot.chromeStatus.isRunning ? "Yes" : "No"}
                  </span>
                  <span className="cap-chip">
                    Default HTTPS browser:{" "}
                    {snapshot.chromeStatus.isDefaultHttpsBrowser ? "Chrome" : "Other / Unset"}
                  </span>
                  <span className="cap-chip cap-unavailable">
                    Existing tab DOM reuse:{" "}
                    {snapshot.chromeStatus.tabReuseSupported
                      ? "Enabled"
                      : "Unavailable (Extension required; no CDP debugging)"}
                  </span>
                </div>
                <p className="calc-note">{snapshot.chromeStatus.passwordManagerNote}</p>
              </section>

              <section className="provider-status-card" aria-label="Chrome Companion Extension Bridge">
                <div className="provider-head">
                  <div>
                    <b>Chrome Companion Extension Bridge (Native Messaging)</b>
                    <p className="calc-note">
                      Load <code>chrome-extension/dist</code> unpacked in{" "}
                      <code>chrome://extensions</code> (Developer mode), then register its
                      32-character Extension ID below for <code>com.tatkalx.bridge</code>.
                    </p>
                  </div>
                  <span
                    className={`precision-badge ${snapshot.bridgeState.connected ? "confirmed" : "estimated"}`}
                  >
                    {snapshot.bridgeState.connected ? "Extension Connected" : "Not Connected"}
                  </span>
                </div>
                {!snapshot.bridgeState.connected && (
                  <div className="uncertainty-banner">
                    Chrome Companion Extension is not currently connected. Existing copy-assistance
                    and manual Chrome launch continue working normally without the extension.
                  </div>
                )}
                <div className="capability-row">
                  <span className="cap-chip">
                    Native host: {snapshot.bridgeState.hostRegistered ? "Registered" : "Not Registered"}
                  </span>
                  <span className="cap-chip">
                    Extension: {snapshot.bridgeState.connected ? "Connected" : "Disconnected"}
                  </span>
                  <span className="cap-chip">
                    IRCTC page: {snapshot.bridgeState.pageState}
                  </span>
                  <span className="cap-chip">
                    Last sync:{" "}
                    {snapshot.bridgeState.lastSuccessfulSyncIst
                      ? fmtIstIso(snapshot.bridgeState.lastSuccessfulSyncIst)
                      : "Never"}
                  </span>
                </div>
                <div className="capability-row">
                  <span className="cap-chip">
                    Last command ID:{" "}
                    {snapshot.bridgeState.lastCommandId
                      ? `${snapshot.bridgeState.lastCommandId.slice(0, 8)}… (${snapshot.bridgeState.lastCommandType ?? "Prep"})`
                      : "None"}
                  </span>
                  <span
                    className={`precision-badge ${
                      snapshot.bridgeState.lastCommandStatus === "succeeded"
                        ? "confirmed"
                        : "estimated"
                    }`}
                  >
                    Result: {snapshot.bridgeState.lastCommandStatus ?? "idle"}
                  </span>
                  <span className="cap-chip">
                    Prepared:{" "}
                    {snapshot.bridgeState.fieldResults.filter((f) => f.matched).length}/
                    {snapshot.bridgeState.fieldResults.length}
                  </span>
                  <span className="cap-chip">
                    Active queue: {snapshot.bridgeState.pendingCommandCount}
                  </span>
                </div>
                {(snapshot.bridgeState.lastCommandSummary || snapshot.bridgeState.lastSummary) && (
                  <p className="calc-note">
                    {snapshot.bridgeState.lastCommandSummary ?? snapshot.bridgeState.lastSummary}
                  </p>
                )}
                {snapshot.bridgeState.fieldResults.length > 0 && (
                  <div className="route-stops-list" aria-label="Bridge field verification results">
                    {snapshot.bridgeState.fieldResults.map((fr, idx) => (
                      <div key={`${fr.field}-${idx}`} className="route-stop-row">
                        <span>
                          <b>{fr.field}:</b> {fr.matched ? "Verified" : fr.reason ?? "Manual check"}
                        </span>
                        <span className={`precision-badge ${fr.matched ? "confirmed" : "estimated"}`}>
                          {fr.matched ? "Matched" : "Manual"}
                        </span>
                      </div>
                    ))}
                  </div>
                )}
                <div className="pnr-save-row">
                  <input
                    value={bridgeExtensionId}
                    placeholder={
                      snapshot.bridgeState.registeredExtensionId ??
                      "32-char Chrome Extension ID (a-p)"
                    }
                    onChange={(e) => setBridgeExtensionId(e.target.value)}
                  />
                  <button
                    type="button"
                    className="secondary-btn"
                    onClick={() => void handleRegisterBridge()}
                  >
                    Register Native Host
                  </button>
                  <button
                    type="button"
                    className="secondary-btn"
                    onClick={() => void handleUnregisterBridge()}
                  >
                    Unregister Host
                  </button>
                </div>
                {active && (
                  <div className="backup-actions">
                    <button
                      type="button"
                      className="secondary-btn"
                      onClick={() => void handleQueueBridgePrep("journey", active.id)}
                    >
                      Send Journey Prep to Chrome
                    </button>
                    <button
                      type="button"
                      className="secondary-btn"
                      onClick={() => void handleQueueBridgePrep("passengers", active.id)}
                    >
                      Send Passenger Prep to Chrome
                    </button>
                  </div>
                )}
              </section>

              <section className="provider-status-card" aria-label="Login and Chrome Password Manager">
                <div className="provider-head">
                  <div>
                    <b>Login &amp; Chrome Password Manager ({copilotLoginState})</b>
                    <p className="calc-note">
                      TatkalX opens <code>https://www.irctc.co.in/nget/train-search</code> in your
                      existing Chrome profile so Chrome Password Manager handles saved IRCTC
                      usernames and passwords natively. TatkalX never reads Chrome credential files
                      or stores passwords.
                    </p>
                  </div>
                </div>
                <div className="backup-actions">
                  <button
                    type="button"
                    className="secondary-btn"
                    onClick={() => {
                      setCopilotLoginState("credentialsAvailableInChrome");
                      setCopilotStepStatus("waitingForYou");
                      setCopilotMessage(
                        "If Chrome autofill did not appear, click the IRCTC username input or verify your saved entry in chrome://password-manager/passwords."
                      );
                    }}
                  >
                    Autofill Help
                  </button>
                  <button
                    type="button"
                    className="secondary-btn"
                    onClick={() => {
                      setCopilotLoginState("waitingForCaptcha");
                      setCopilotStepStatus("waitingForYou");
                      setCopilotMessage("Solve visible CAPTCHA and OTP inside Chrome.");
                    }}
                  >
                    Waiting for CAPTCHA / OTP
                  </button>
                  <button
                    type="button"
                    className="secondary-btn"
                    onClick={() => {
                      setCopilotLoginState("authenticated");
                      setCopilotStepStatus("completed");
                      setCopilotMessage(
                        "Authenticated in Chrome. Review prepared journey & passenger details below."
                      );
                    }}
                  >
                    Confirm Authenticated
                  </button>
                  <button
                    type="button"
                    className="secondary-btn"
                    onClick={() => {
                      setCopilotLoginState("sessionExpired");
                      setCopilotStepStatus("attentionRequired");
                      setCopilotMessage(
                        "Session expired. Re-open IRCTC in Chrome and sign in with Chrome Password Manager."
                      );
                    }}
                  >
                    Session Expired
                  </button>
                </div>
              </section>

              <section className="provider-status-card" aria-label="Network recovery and retry controls">
                <div className="provider-head">
                  <div>
                    <b>Network Recovery &amp; Bounded Retry</b>
                    <p className="calc-note">
                      {retryMessage}
                      {retryActive ? ` (${retryCountdownSec}s remaining)` : ""}
                    </p>
                  </div>
                  <div className="backup-actions">
                    <button
                      type="button"
                      className="secondary-btn"
                      disabled={retryActive}
                      onClick={handleStartRecoverableRetry}
                    >
                      Schedule Retry ({retryAttempt}/4)
                    </button>
                    <button
                      type="button"
                      className="secondary-btn"
                      disabled={!retryActive}
                      onClick={handleCancelRetries}
                    >
                      Cancel Retries
                    </button>
                    <button
                      type="button"
                      className="secondary-btn"
                      onClick={() => {
                        setRetryAttempt(0);
                        setRetryActive(false);
                        setRetryCountdownSec(0);
                        setRetryMessage("Network retry counter reset.");
                      }}
                    >
                      Reset
                    </button>
                  </div>
                </div>
              </section>

              <section className="provider-status-card" aria-label="Journey and passenger preparation">
                <div className="provider-head">
                  <div>
                    <b>Permitted Journey &amp; Passenger Preparation</b>
                    <p className="calc-note">
                      {active
                        ? `${active.trainNumber} · ${active.trainName} (${active.from} → ${active.to})`
                        : "Select or create a journey first."}
                    </p>
                  </div>
                  {active && (
                    <button
                      type="button"
                      className="primary-btn"
                      onClick={() => void handlePrepareCopilotPlan(active.id)}
                    >
                      Prepare Copilot Checklist
                    </button>
                  )}
                </div>

                {copilotPlan && (
                  <>
                    {copilotPlan.blockers.length > 0 && (
                      <div className="uncertainty-banner">
                        {copilotPlan.blockers.join(" ")}
                      </div>
                    )}
                    <div className="route-stops-list">
                      {copilotPlan.journeyFields.map((f) => (
                        <div key={f.fieldKey} className="route-stop-row">
                          <span>
                            <b>{f.label}:</b> {f.valuePreview}
                          </span>
                          <button
                            type="button"
                            className="secondary-btn"
                            onClick={() => copy(f.valuePreview)}
                          >
                            Copy
                          </button>
                        </div>
                      ))}
                      {copilotPlan.passengers.map((p) => (
                        <div key={p.index} className="route-stop-row">
                          <span>
                            <b>P{p.index}:</b> {p.name} · {p.age} · {p.gender} · {p.berth}
                          </span>
                          <button
                            type="button"
                            className="secondary-btn"
                            onClick={() => copy(p.name)}
                          >
                            Copy Name
                          </button>
                        </div>
                      ))}
                    </div>

                    <div className="checklist">
                      {copilotPlan.finalReviewChecklist.map((item, idx) => (
                        <label className="check-row" key={item}>
                          <input
                            type="checkbox"
                            checked={Boolean(copilotChecklistDone[idx])}
                            onChange={(e) =>
                              setCopilotChecklistDone((prev) =>
                                prev.map((v, k) => (k === idx ? e.target.checked : v))
                              )
                            }
                          />
                          <span className="fake-check">
                            {copilotChecklistDone[idx] ? "✓" : ""}
                          </span>
                          <span>{item}</span>
                        </label>
                      ))}
                    </div>
                  </>
                )}
              </section>

              <section className="provider-status-card" aria-label="Booking confirmation and PNR">
                <div className="provider-head">
                  <div>
                    <b>Booking Confirmation &amp; PNR Management</b>
                    <p className="calc-note">
                      Live automatic PNR status tracking is unavailable (no authorized CRIS/IRCTC
                      API). Paste visible IRCTC confirmation text to verify a 10-digit PNR, then
                      confirm before saving locally.
                    </p>
                  </div>
                </div>
                <div className="input-with-btn">
                  <input
                    value={pnrPasteText}
                    placeholder="Paste visible IRCTC confirmation message containing PNR…"
                    onChange={(e) => setPnrPasteText(e.target.value)}
                  />
                  <button
                    type="button"
                    className="secondary-btn"
                    onClick={() => void handleDetectPnr()}
                  >
                    Verify Text
                  </button>
                </div>
                {pnrDetection && <p className="calc-note">{pnrDetection.message}</p>}
                {active && (
                  <div className="pnr-save-row">
                    <input
                      value={manualPnrInput}
                      placeholder="10-digit PNR"
                      onChange={(e) =>
                        setManualPnrInput(e.target.value.replace(/\D/g, "").slice(0, 10))
                      }
                    />
                    <input
                      value={manualPnrNote}
                      placeholder="Optional note (e.g. Manual confirmation)"
                      onChange={(e) => setManualPnrNote(e.target.value)}
                    />
                    <button
                      type="button"
                      className="primary-btn"
                      onClick={() => void handleSavePnr(active)}
                    >
                      Confirm &amp; Save PNR
                    </button>
                  </div>
                )}
                {snapshot.pnrRecords.length > 0 && (
                  <div className="backup-list">
                    {snapshot.pnrRecords.map((rec) => (
                      <div key={rec.id} className="backup-row">
                        <div className="backup-meta">
                          <b>
                            PNR {rec.pnrNumber} · Train {rec.trainNumber} ({rec.journeyDate})
                          </b>
                          <span>{rec.statusNote}</span>
                        </div>
                        <button
                          type="button"
                          className="secondary-btn"
                          onClick={() => void handleDeletePnr(rec.id)}
                        >
                          Remove
                        </button>
                      </div>
                    ))}
                  </div>
                )}
              </section>
            </div>
          )}
        </div>

        <footer>
          <span>Made for calmer, better-prepared journeys.</span>
          <span>Bookings and payments always remain under your control.</span>
        </footer>
      </main>

      {modal && (
        <div
          className="modal-backdrop"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) setModal(false);
          }}
        >
          <div
            className="modal"
            role="dialog"
            aria-modal="true"
            aria-labelledby="journey-modal-title"
          >
            <div className="modal-head">
              <div>
                <div className="eyebrow">{editing ? "UPDATE PRESET" : "NEW PRESET"}</div>
                <h2 id="journey-modal-title">{editing ? "Edit journey" : "Create a journey"}</h2>
              </div>
              <button
                type="button"
                className="close-btn"
                aria-label="Close journey dialog"
                onClick={() => setModal(false)}
              >
                ×
              </button>
            </div>
            <div className="train-search-panel">
              <div className="input-with-btn">
                <input
                  value={trainSearchQuery}
                  placeholder="Search reference trains by number or name (e.g. 12301, Rajdhani, Shatabdi)"
                  onChange={(e) => setTrainSearchQuery(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      void handleSearchTrains();
                    }
                  }}
                />
                <button
                  type="button"
                  className="secondary-btn"
                  disabled={trainSearchLoading}
                  onClick={() => void handleSearchTrains()}
                >
                  {trainSearchLoading ? "Searching…" : "Search Trains"}
                </button>
              </div>
              {trainSearchError && <p className="calc-note">{trainSearchError}</p>}
              {trainSearchResponse && (
                <div className="train-search-results">
                  <small className="provider-meta">
                    {trainSearchResponse.provider.providerName} · {trainSearchResponse.notice}
                  </small>
                  {trainSearchResponse.results.length === 0 ? (
                    <p className="calc-note">
                      No matching train found in local reference data. Enter the 5-digit train
                      number and stations manually below.
                    </p>
                  ) : (
                    <div className="train-result-list">
                      {trainSearchResponse.results.map((item) => (
                        <button
                          key={item.trainNumber}
                          type="button"
                          className="train-result-btn"
                          onClick={() => void handleSelectSearchedTrain(item)}
                        >
                          <div>
                            <b>
                              {item.trainNumber} · {item.trainName}
                            </b>
                            <span>
                              {item.originStation} → {item.destinationStation} · {item.source}
                            </span>
                          </div>
                          <span className={`precision-badge ${item.isLive ? "confirmed" : "estimated"}`}>
                            {freshnessLabel(item.freshness, item.isLive)}
                          </span>
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              )}
            </div>
            <div className="form-grid">
              <Field label="Journey nickname">
                <input
                  value={form.label}
                  placeholder="e.g. Home to college"
                  onChange={(e) => setForm((f) => ({ ...f, label: e.target.value }))}
                />
              </Field>
              <Field label="Train number *">
                <div className="input-with-btn">
                  <input
                    value={form.trainNumber}
                    placeholder="e.g. 12301"
                    onChange={(e) => {
                      setTrainLookup(null);
                      setRouteReport(null);
                      setForm((f) => ({
                        ...f,
                        trainNumber: e.target.value.replace(/\D/g, "").slice(0, 5),
                      }));
                    }}
                  />
                  <button
                    type="button"
                    className="secondary-btn"
                    onClick={() => void handleLookupTrain()}
                  >
                    Lookup
                  </button>
                </div>
              </Field>
              <Field label="Train name *" wide>
                <input
                  value={form.trainName}
                  placeholder="Train name"
                  onChange={(e) => setForm((f) => ({ ...f, trainName: e.target.value }))}
                />
              </Field>
              <StationField
                label="From station (origin) *"
                value={form.from}
                placeholder="Search code or name (e.g. HWH)"
                onChange={(val) => {
                  setRouteReport(null);
                  setForm((f) => ({ ...f, from: val }));
                }}
              />
              <StationField
                label="To station (destination) *"
                value={form.to}
                placeholder="Search code or name (e.g. NDLS)"
                onChange={(val) => {
                  setRouteReport(null);
                  setForm((f) => ({ ...f, to: val }));
                }}
              />
              <Field label="Journey date *">
                <input
                  type="date"
                  min={todayIstYmd()}
                  value={form.journeyDate}
                  onChange={(e) => setForm((f) => ({ ...f, journeyDate: e.target.value }))}
                />
              </Field>
              <Field label="Travel class">
                <select
                  value={form.travelClass}
                  onChange={(e) =>
                    setForm((f) => ({ ...f, travelClass: e.target.value as TravelClass }))
                  }
                >
                  {classes.map((c) => (
                    <option key={c} value={c}>
                      {UNSUPPORTED_TATKAL_CLASSES.has(c) ? `${c} (No ordinary Tatkal)` : c}
                    </option>
                  ))}
                </select>
              </Field>
              <Field label="Originating station departure date">
                <input
                  type="date"
                  value={form.originDepartureDate ?? ""}
                  onChange={(e) =>
                    setForm((f) => ({ ...f, originDepartureDate: e.target.value }))
                  }
                />
              </Field>
              <Field label="Originating departure time (IST)">
                <input
                  type="time"
                  value={form.originDepartureTime ?? ""}
                  onChange={(e) =>
                    setForm((f) => ({ ...f, originDepartureTime: e.target.value }))
                  }
                />
              </Field>
              <StationField
                label="Boarding station (if different)"
                value={form.boardingStation ?? ""}
                placeholder="Optional boarding station"
                onChange={(val) => {
                  setRouteReport(null);
                  setForm((f) => ({ ...f, boardingStation: val }));
                }}
              />
              <Field label="Boarding date (if different)">
                <input
                  type="date"
                  value={form.boardingDate ?? ""}
                  onChange={(e) => setForm((f) => ({ ...f, boardingDate: e.target.value }))}
                />
              </Field>
              <Field label="Preparation lead time">
                <select
                  value={form.leadTimeMinutes}
                  onChange={(e) =>
                    setForm((f) => ({ ...f, leadTimeMinutes: Number(e.target.value) }))
                  }
                >
                  {leadTimes.map((m) => (
                    <option key={m} value={m}>
                      {m === 0 ? "At opening (0 min)" : `${m} min before opening`}
                    </option>
                  ))}
                </select>
              </Field>
              <div className="field toggle-field">
                <span>Automation & confirmation</span>
                <label className="inline-check">
                  <input
                    type="checkbox"
                    checked={form.originDateConfirmed}
                    onChange={(e) =>
                      setForm((f) => ({ ...f, originDateConfirmed: e.target.checked }))
                    }
                  />
                  <span>Originating date confirmed</span>
                </label>
                <label className="inline-check">
                  <input
                    type="checkbox"
                    checked={form.routeConfirmed}
                    onChange={(e) =>
                      setForm((f) => ({ ...f, routeConfirmed: e.target.checked }))
                    }
                  />
                  <span>I manually confirm this train route against official IRCTC</span>
                </label>
                <label className="inline-check">
                  <input
                    type="checkbox"
                    checked={form.automaticMode}
                    onChange={(e) =>
                      setForm((f) => ({ ...f, automaticMode: e.target.checked }))
                    }
                  />
                  <span>Enable Automatic Mode</span>
                </label>
              </div>
            </div>

            {trainLookup && (
              <div className="provider-box">
                <div className="provider-head">
                  <b>{trainLookup.providerName}</b>
                  <div className="backup-actions">
                    <span className={`precision-badge ${trainLookup.isLive ? "confirmed" : "estimated"}`}>
                      {trainLookup.schedule
                        ? freshnessLabel(trainLookup.schedule.freshness, trainLookup.isLive)
                        : "Unavailable"}
                    </span>
                    <button
                      type="button"
                      className="secondary-btn"
                      onClick={() => void handleLookupTrain(true)}
                    >
                      Refresh
                    </button>
                  </div>
                </div>
                <p>{trainLookup.notice}</p>
                {trainLookup.schedule && (
                  <>
                    <small className="provider-meta">
                      Origin: {trainLookup.schedule.originStation} →{" "}
                      {trainLookup.schedule.destinationStation}
                      {trainLookup.schedule.originDepartureTime
                        ? ` · Origin Dep ${trainLookup.schedule.originDepartureTime}`
                        : ""}
                      {trainLookup.schedule.operatingDays?.length
                        ? ` · Runs: ${trainLookup.schedule.operatingDays.join(", ")}`
                        : ""}
                      {" · "}Updated {fmtIstIso(trainLookup.schedule.retrievedAtIst)}
                    </small>
                    <div className="route-stops-list" aria-label="Train route and timings">
                      {trainLookup.schedule.route.map((stop) => (
                        <div key={stop.sequence} className="route-stop-row">
                          <span>
                            <b>
                              {stop.sequence}. {stop.stationCode}
                            </b>{" "}
                            {stop.stationName}
                          </span>
                          <small>
                            Arr {stop.arrivalTime ?? "Origin"} · Dep {stop.departureTime ?? "Term"}
                            {stop.dayOffset > 0 ? ` (+${stop.dayOffset}d)` : ""}
                          </small>
                        </div>
                      ))}
                    </div>
                  </>
                )}
              </div>
            )}

            <div className="route-verify-row">
              <button
                type="button"
                className="secondary-btn"
                onClick={() => void handleValidateRoute()}
              >
                Verify route against provider
              </button>
              {routeReport && (
                <span
                  className={`precision-badge ${routeReport.status === "providerVerified" ? "confirmed" : "estimated"}`}
                >
                  {routeReport.status === "providerVerified"
                    ? "Provider Verified"
                    : routeReport.status === "offlineReference"
                      ? "Offline Reference"
                      : routeReport.status === "staleCached"
                        ? "Stale Cache"
                        : "Unverified Manual"}
                </span>
              )}
            </div>
            {routeReport && <p className="calc-note">{routeReport.note}</p>}

            {UNSUPPORTED_TATKAL_CLASSES.has(form.travelClass) ? (
              <div className="modal-preview">
                <b>Class {form.travelClass}:</b> Ordinary Tatkal scheduling is not supported for{" "}
                {form.travelClass} under official IRCTC Tatkal FAQ rules.
              </div>
            ) : (
              modalPreview && (
                <div className="modal-preview">
                  <b>
                    {modalPreview.precision === "confirmed" ? "Confirmed" : "Estimated"} IST
                    Schedule:
                  </b>{" "}
                  Triggers {modalPreview.triggerTimeIstLabel} · Opens{" "}
                  {modalPreview.openingTimeIstLabel} (from {modalPreview.sourceDate})
                </div>
              )
            )}

            <div className="passenger-form-head">
              <div>
                <h3>Passengers</h3>
                <p>Protected locally; never store passwords, OTPs, UPI PINs, or Aadhaar.</p>
              </div>
              <button className="secondary-btn" onClick={addPassenger}>
                ＋ Add passenger
              </button>
            </div>
            {form.passengers.map((p, i) => (
              <div className="passenger-edit" key={p.id}>
                <div className="passenger-index">{String(i + 1).padStart(2, "0")}</div>
                <input
                  aria-label="Passenger name"
                  placeholder="Full name"
                  value={p.name}
                  onChange={(e) => updatePassenger(p.id, { name: e.target.value })}
                />
                <input
                  aria-label="Age"
                  type="number"
                  min="1"
                  max="120"
                  value={p.age}
                  onChange={(e) => updatePassenger(p.id, { age: Number(e.target.value) })}
                />
                <select
                  aria-label="Gender"
                  value={p.gender}
                  onChange={(e) =>
                    updatePassenger(p.id, { gender: e.target.value as Passenger["gender"] })
                  }
                >
                  <option>Male</option>
                  <option>Female</option>
                  <option>Transgender</option>
                </select>
                <select
                  aria-label="Berth preference"
                  value={p.berth || "No preference"}
                  onChange={(e) => updatePassenger(p.id, { berth: e.target.value })}
                >
                  {berths.map((b) => (
                    <option key={b}>{b}</option>
                  ))}
                </select>
                <button className="remove-btn" onClick={() => removePassenger(p.id)}>
                  ×
                </button>
              </div>
            ))}
            <div className="modal-foot">
              <span>* Required fields</span>
              <button className="primary-btn" onClick={() => void saveForm()}>
                Save journey <span>→</span>
              </button>
            </div>
          </div>
        </div>
      )}
      {pendingRestore && (
        <div
          className="modal-backdrop"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget && !backupBusy) setPendingRestore(null);
          }}
        >
          <div
            className="modal confirm-modal"
            role="alertdialog"
            aria-modal="true"
            aria-labelledby="restore-modal-title"
          >
            <div className="modal-head">
              <div>
                <div className="eyebrow">CONFIRM RESTORE</div>
                <h2 id="restore-modal-title">Restore SQLite Backup?</h2>
              </div>
              <button
                type="button"
                className="close-btn"
                aria-label="Close restore confirmation"
                disabled={backupBusy}
                onClick={() => setPendingRestore(null)}
              >
                ×
              </button>
            </div>
            <p className="calc-note">
              Restoring <b>{pendingRestore.fileName}</b> ({pendingRestore.journeyCount} journeys,{" "}
              {pendingRestore.jobCount} jobs, {pendingRestore.activityCount} log entries) will
              replace your current journeys, schedules, settings, and activity history.
            </p>
            <p className="calc-note">
              TatkalX will automatically create a pre-restore safety backup of your current database
              before applying this restore, and will re-evaluate restored schedules without launching
              any missed jobs.
            </p>
            {pendingRestore.dpapiWarning && (
              <div className="uncertainty-banner">{pendingRestore.dpapiWarning}</div>
            )}
            <div className="modal-actions">
              <button
                type="button"
                className="secondary-btn"
                disabled={backupBusy}
                onClick={() => setPendingRestore(null)}
              >
                Cancel
              </button>
              <button
                type="button"
                className="primary-btn"
                disabled={backupBusy}
                onClick={() => void handleConfirmRestore()}
              >
                {backupBusy ? "Restoring…" : "Create Safety Backup & Restore"}
              </button>
            </div>
          </div>
        </div>
      )}

      {notice && (
        <div className="toast" role="status" aria-live="polite">
          ✓ &nbsp;{notice}
        </div>
      )}
    </div>
  );
}

function Stat({
  label,
  value,
  icon,
  note,
}: {
  label: string;
  value: string;
  icon: string;
  note: string;
}) {
  return (
    <div className="stat-card">
      <div className="stat-top">
        <span>{label}</span>
        <i>{icon}</i>
      </div>
      <strong>{value}</strong>
      <small>{note}</small>
    </div>
  );
}

function Field({
  label,
  children,
  wide = false,
}: {
  label: string;
  children: React.ReactNode;
  wide?: boolean;
}) {
  return (
    <label className={`field ${wide ? "wide" : ""}`}>
      <span>{label}</span>
      {children}
    </label>
  );
}

function StationField({
  label,
  value,
  placeholder,
  onChange,
}: {
  label: string;
  value: string;
  placeholder: string;
  onChange: (next: string) => void;
}) {
  const [matches, setMatches] = useState<StationRecord[]>([]);
  const [open, setOpen] = useState(false);

  async function queryStations(q: string) {
    try {
      const res = await searchStationsNative(q);
      setMatches(res.results);
    } catch {
      setMatches([]);
    }
  }

  const normalized = value.trim().toUpperCase();
  const inReferenceDir = normalized.length > 0 && matches.some((m) => m.code === normalized);

  return (
    <div className="field station-field">
      <div className="station-label-row">
        <span>{label}</span>
        {normalized && (
          <small className={inReferenceDir ? "verified-tag" : "unverified-tag"}>
            {inReferenceDir ? "Reference Match" : "Manual / Unverified"}
          </small>
        )}
      </div>
      <input
        value={value}
        placeholder={placeholder}
        onFocus={() => {
          setOpen(true);
          void queryStations(value);
        }}
        onBlur={() => {
          window.setTimeout(() => setOpen(false), 160);
        }}
        onChange={(e) => {
          const next = e.target.value.toUpperCase();
          onChange(next);
          setOpen(true);
          void queryStations(next);
        }}
      />
      {open && matches.length > 0 && (
        <div className="station-dropdown">
          {matches.map((st) => (
            <button
              type="button"
              key={st.code}
              className="station-option"
              onMouseDown={(e) => {
                e.preventDefault();
                onChange(st.code);
                setOpen(false);
              }}
            >
              <b>{st.code}</b>
              <span>
                {st.name} · {st.city}, {st.state}
              </span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

function JourneyCard({
  journey: j,
  job,
  readiness,
  isNext,
  onEdit,
  onDuplicate,
  onDelete,
  onCopy,
  onToggleAuto,
}: {
  journey: Journey;
  job?: ScheduleJob;
  readiness?: JourneyReadinessReport;
  isNext?: boolean;
  onEdit: () => void;
  onDuplicate: () => void;
  onDelete: () => void;
  onCopy: (s: string) => void;
  onToggleAuto: () => void;
}) {
  const preview = computeIstOpeningPreview(j);
  const status = job?.status ?? (j.automaticMode ? "scheduled" : "disabled");
  return (
    <div className="journey-card">
      <div className="journey-card-top">
        <div className="train-badge">↗</div>
        <div className="train-title">
          <b>{j.trainName}</b>
          <small>
            #{j.trainNumber} · {j.travelClass} · {j.label || "Saved journey"}
            {j.boardingStation ? ` · Boarding ${j.boardingStation}` : ""}
          </small>
        </div>
        <div className="journey-actions">
          {isNext && <span className="precision-badge confirmed">Next Up</span>}
          {readiness && (
            <span className={`precision-badge ${readiness.isReady ? "confirmed" : "estimated"}`}>
              {readiness.isReady ? "Ready" : `${readiness.blockingReasons.length} Blocker(s)`}
            </span>
          )}
          <span className={`status-badge ${status}`}>{statusLabel(status)}</span>
          <button onClick={onToggleAuto}>{j.automaticMode ? "Auto: On" : "Auto: Off"}</button>
          <button onClick={onEdit}>Edit</button>
          <button onClick={onDuplicate}>Duplicate</button>
          <button
            className="danger-text"
            onClick={() => {
              if (confirm("Delete this saved journey?")) onDelete();
            }}
          >
            Delete
          </button>
        </div>
      </div>
      <div className="route-line">
        <div>
          <small>FROM</small>
          <b>{j.from}</b>
        </div>
        <div className="route-track">
          <span />
          <i>➜</i>
          <span />
        </div>
        <div className="route-dest">
          <small>TO</small>
          <b>{j.to}</b>
        </div>
      </div>
      <div className="journey-bottom">
        <span>▣ {fmtDate(j.journeyDate)}</span>
        <span>
          ♙ {j.passengers.length} passenger{j.passengers.length === 1 ? "" : "s"}
        </span>
        <span>◷ {preview ? preview.openingTimeIstLabel : "—"}</span>
        <button
          onClick={() =>
            onCopy(
              `${j.trainNumber} ${j.trainName}\n${j.from} to ${j.to}\n${j.journeyDate}\nClass: ${j.travelClass}\n${j.passengers.map((p) => `${p.name}, ${p.age}, ${p.gender}`).join("\n")}`
            )
          }
        >
          Copy details ↗
        </button>
      </div>
    </div>
  );
}
