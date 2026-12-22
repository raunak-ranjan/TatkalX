export type TravelClass = "1A" | "FC" | "EC" | "2A" | "3A" | "3E" | "CC" | "SL" | "2S";

export type Passenger = {
  id: string;
  name: string;
  age: number;
  gender: "Male" | "Female" | "Transgender";
  berth: string;
};

export type Journey = {
  id: string;
  label: string;
  trainNumber: string;
  trainName: string;
  from: string;
  to: string;
  journeyDate: string;
  originDepartureDate?: string | null;
  originDepartureTime?: string | null;
  boardingStation?: string | null;
  boardingDate?: string | null;
  originDateConfirmed: boolean;
  routeConfirmed: boolean;
  travelClass: TravelClass;
  passengers: Passenger[];
  automaticMode: boolean;
  leadTimeMinutes: number;
  createdAt: number;
};

export type ScheduleStatus =
  | "disabled"
  | "scheduled"
  | "preparing"
  | "browserReady"
  | "actionNeeded"
  | "completed"
  | "missed"
  | "cancelled"
  | "failed";

export type CalculationPrecision = "confirmed" | "estimated";

export type ScheduleJob = {
  id: string;
  journeyId: string;
  idempotencyKey: string;
  status: ScheduleStatus;
  openingTimeIst: string;
  triggerTimeIst: string;
  openingTimestampMs: number;
  triggerTimestampMs: number;
  sourceDate: string;
  precision: CalculationPrecision;
  calculationNote: string;
  leadTimeMinutes: number;
  lastError?: string | null;
  triggeredAt?: string | null;
  updatedAt: number;
};

export type ActivityLevel = "info" | "success" | "warning" | "error";

export type ActivityEntry = {
  id: string;
  timestampIst: string;
  timestampMs: number;
  journeyId?: string | null;
  jobId?: string | null;
  level: ActivityLevel;
  action: string;
  stateTransition?: string | null;
  success: boolean;
  message: string;
};

export type BrowserReadiness = {
  ready: boolean;
  handler?: string | null;
  detail: string;
};

export type ReadinessCheck = {
  key: string;
  label: string;
  passed: boolean;
  detail: string;
};

export type JourneyReadinessReport = {
  journeyId: string;
  isReady: boolean;
  checks: ReadinessCheck[];
  blockingReasons: string[];
};

export type StationRecord = {
  code: string;
  name: string;
  city: string;
  state: string;
  aliases?: string[];
  source: string;
  datasetVersion: string;
  updatedAtIst?: string;
  verified: boolean;
};

export type DatasetProvenance = {
  source: string;
  license: string;
  version: string;
  updatedAtIst?: string;
};

export type StationSearchResponse = {
  query: string;
  results: StationRecord[];
  provenance: DatasetProvenance;
};

export type FreshnessStatus =
  | "live"
  | "cached"
  | "stale"
  | "offlineReference"
  | "unverified"
  | "unavailable";

export type ProviderCapabilities = {
  supportsStationSearch: boolean;
  supportsTrainSearch: boolean;
  supportsTrainRoutes: boolean;
  supportsRunningStatus: boolean;
  supportsSeatAvailability: boolean;
};

export type ProviderHealth =
  | "healthy"
  | "degraded"
  | "offlineReference"
  | "unconfigured";

export type ProviderMetadata = {
  providerId: string;
  providerName: string;
  documentationUrl?: string | null;
  isLive: boolean;
  freshnessWindowMinutes: number;
  capabilities: ProviderCapabilities;
  healthStatus: ProviderHealth;
  credentialsConfigured: boolean;
  statusNote: string;
};

export type TrainSearchQuery = {
  trainNumber: string;
  trainName: string;
  fromStation: string;
  toStation: string;
};

export type TrainSearchResult = {
  trainNumber: string;
  trainName: string;
  originStation: string;
  destinationStation: string;
  source: string;
  freshness: FreshnessStatus;
  isLive: boolean;
  retrievedAtIst: string;
};

export type TrainSearchResponse = {
  results: TrainSearchResult[];
  provider: ProviderMetadata;
  manualFallbackRequired: boolean;
  notice: string;
};

export type RouteStop = {
  sequence: number;
  stationCode: string;
  stationName: string;
  arrivalTime?: string | null;
  departureTime?: string | null;
  dayOffset: number;
};

export type TrainScheduleInfo = {
  trainNumber: string;
  trainName: string;
  originStation: string;
  destinationStation: string;
  route: RouteStop[];
  operatingDays?: string[] | null;
  originDepartureTime?: string | null;
  source: string;
  retrievedAtIst: string;
  freshness: FreshnessStatus;
  isLive: boolean;
};

export type TrainLookupResponse = {
  trainNumber: string;
  schedule?: TrainScheduleInfo | null;
  providerId: string;
  providerName: string;
  isLive: boolean;
  manualFallbackRequired: boolean;
  notice: string;
};

export type RouteValidationStatus =
  | "providerVerified"
  | "offlineReference"
  | "staleCached"
  | "unverified";

export type RouteValidationReport = {
  status: RouteValidationStatus;
  originStation: string;
  effectiveBoardingStation: string;
  destinationStation: string;
  boardingDayOffset: number;
  freshness: FreshnessStatus;
  manualConfirmationRequired: boolean;
  note: string;
};

export type AppSettings = {
  notificationsEnabled: boolean;
  closeToTray: boolean;
  startMinimized: boolean;
  autostartEnabled: boolean;
};

export type AutomationSnapshot = {
  journeys: Journey[];
  jobs: ScheduleJob[];
  readinessReports: JourneyReadinessReport[];
  browserReadiness: BrowserReadiness;
  chromeStatus: ChromeStatus;
  bridgeState: NativeBridgeState;
  providerMetadata: ProviderMetadata;
  pnrRecords: PnrRecord[];
  activityLog: ActivityEntry[];
  paused: boolean;
  protectionMode: string;
  autostartEnabled: boolean;
  settings: AppSettings;
};

export type BackupMetadata = {
  fileName: string;
  path: string;
  sizeBytes: number;
  schemaVersion: number;
  journeyCount: number;
  jobCount: number;
  activityCount: number;
  dpapiCompatible: boolean;
  unreadableJourneys: number;
  dpapiWarning?: string | null;
  integrityOk: boolean;
};

export type BackupSummary = {
  path: string;
  fileName: string;
  sizeBytes: number;
  schemaVersion: number;
  journeyCount: number;
  jobCount: number;
  activityCount: number;
  createdAtIst: string;
  dpapiNote: string;
};

export type RestoreSummary = {
  restoredFrom: string;
  safetyBackupPath: string;
  journeyCount: number;
  jobCount: number;
  activityCount: number;
  dpapiWarning?: string | null;
};

export type ChromeStatus = {
  installed: boolean;
  executablePath?: string | null;
  isRunning: boolean;
  isDefaultHttpsBrowser: boolean;
  tabReuseSupported: boolean;
  passwordManagerNote: string;
  detail: string;
};

export type CopilotLoginState =
  | "browserNotAvailable"
  | "browserLaunching"
  | "loginPageDetected"
  | "credentialsAvailableInChrome"
  | "authenticationRequired"
  | "waitingForCaptcha"
  | "waitingForOtp"
  | "authenticationInProgress"
  | "authenticated"
  | "sessionExpired"
  | "unknownPage"
  | "connectionError";

export type CopilotStepStatus =
  | "ready"
  | "inProgress"
  | "waitingForYou"
  | "attentionRequired"
  | "completed"
  | "failed";

export type CopilotFieldCheck = {
  fieldKey: string;
  label: string;
  valuePreview: string;
  filled: boolean;
  fillMode: string;
  note: string;
};

export type CopilotPassengerPrep = {
  index: number;
  name: string;
  age: number;
  gender: Passenger["gender"];
  berth: string;
  valid: boolean;
};

export type CopilotPreparationPlan = {
  journeyId: string;
  readyForAssistedPrep: boolean;
  stepStatus: CopilotStepStatus;
  blockers: string[];
  journeyFields: CopilotFieldCheck[];
  passengers: CopilotPassengerPrep[];
  manualOnlyFields: string[];
  finalReviewChecklist: string[];
};

export type PnrRecord = {
  id: string;
  journeyId: string;
  pnrNumber: string;
  trainNumber: string;
  journeyDate: string;
  confirmedByUser: boolean;
  statusNote: string;
  createdAtIst: string;
};

export type FieldVerificationResult = {
  field: string;
  matched: boolean;
  reason?: string | null;
};

export type BridgeCommandStatus =
  | "queued"
  | "delivered"
  | "executing"
  | "succeeded"
  | "partiallySucceeded"
  | "failed"
  | "expired";

export type NativeBridgeState = {
  connected: boolean;
  hostRegistered: boolean;
  registeredExtensionId?: string | null;
  pageState: string;
  lastEventType?: string | null;
  lastEventIst?: string | null;
  lastSuccessfulSyncIst?: string | null;
  lastSummary?: string | null;
  detectedPnr?: string | null;
  fieldResults: FieldVerificationResult[];
  pendingCommandCount: number;
  lastCommandId?: string | null;
  lastCommandType?: string | null;
  lastCommandStatus?: BridgeCommandStatus | null;
  lastCommandSummary?: string | null;
};

export type PnrDetectionResult = {
  detectedPnr?: string | null;
  confirmedEvidenceFound: boolean;
  requiresUserConfirmation: boolean;
  message: string;
  liveTrackingAvailable: boolean;
};
