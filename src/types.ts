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
  message: string;
};

export type AutomationSnapshot = {
  journeys: Journey[];
  jobs: ScheduleJob[];
  activityLog: ActivityEntry[];
  paused: boolean;
  protectionMode: string;
  autostartEnabled: boolean;
};
