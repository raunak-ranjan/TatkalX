export const OFFICIAL_IRCTC_ORIGIN = "https://www.irctc.co.in";
export const NATIVE_HOST_NAME = "com.tatkalx.bridge";
export const MAX_TATKAL_PASSENGERS = 4;
export const MAX_NATIVE_MESSAGE_BYTES = 1024 * 1024;

export type IrctcPageState =
  | "IRCTCPageDetected"
  | "LoginPage"
  | "AuthenticationRequired"
  | "Authenticated"
  | "JourneySearchPage"
  | "PassengerDetailsPage"
  | "BookingReviewPage"
  | "PaymentPage"
  | "BookingConfirmationPage"
  | "SessionExpired"
  | "UnknownPage";

export type BridgeEventType =
  | "BrowserConnected"
  | "IRCTCPageDetected"
  | "LoginRequired"
  | "Authenticated"
  | "SessionExpired"
  | "JourneyPageDetected"
  | "JourneyFieldsPrepared"
  | "PassengerFieldsPrepared"
  | "FieldVerificationFailed"
  | "NetworkFailure"
  | "BookingReviewDetected"
  | "BookingConfirmationDetected"
  | "PNRDetected"
  | "ExtensionDisconnected"
  | "Heartbeat"
  | "CommandAck"
  | "CommandResult";

export type BridgeCommandStatus =
  | "queued"
  | "delivered"
  | "executing"
  | "succeeded"
  | "partiallySucceeded"
  | "failed"
  | "expired";

export type DesktopCommandType =
  | "GetState"
  | "PrepareJourney"
  | "PreparePassengers"
  | "CheckPageStatus";

export interface JourneyPrepPayload {
  journeyId: string;
  fromStation: string;
  toStation: string;
  journeyDate: string;
  travelClass: string;
  quota?: string;
}

export interface PassengerPrepItem {
  name: string;
  age: number;
  gender: "Male" | "Female" | "Transgender";
  berth: string;
}

export interface PassengerPrepPayload {
  journeyId: string;
  passengers: PassengerPrepItem[];
}

export interface FieldVerificationResult {
  field: string;
  matched: boolean;
  reason?: string;
}

export interface ExtensionBridgeMessage {
  requestId: string;
  timestampIst: string;
  eventType: BridgeEventType;
  pageState: IrctcPageState;
  commandId?: string;
  commandStatus?: BridgeCommandStatus;
  pnrNumber?: string;
  summary?: string;
  fieldResults?: FieldVerificationResult[];
}

export interface NativeHostResponse {
  ok: boolean;
  requestId: string;
  error?: string;
  pendingCommand?: {
    commandId: string;
    commandType: DesktopCommandType;
    journeyPrep?: JourneyPrepPayload;
    passengerPrep?: PassengerPrepPayload;
  };
}

export function isOfficialIrctcUrl(rawUrl: string): boolean {
  try {
    const parsed = new URL(rawUrl);
    return parsed.protocol === "https:" && parsed.hostname === "www.irctc.co.in";
  } catch {
    return false;
  }
}

export function validateBridgeMessage(msg: unknown): msg is ExtensionBridgeMessage {
  if (!msg || typeof msg !== "object") return false;
  const m = msg as Record<string, unknown>;
  if (typeof m.requestId !== "string" || m.requestId.trim().length === 0) return false;
  if (typeof m.timestampIst !== "string" || m.timestampIst.trim().length === 0) return false;
  if (typeof m.eventType !== "string" || typeof m.pageState !== "string") return false;
  const serializedSize = new TextEncoder().encode(JSON.stringify(msg)).length;
  return serializedSize <= MAX_NATIVE_MESSAGE_BYTES;
}

export function formatIstTimestamp(date = new Date()): string {
  return date.toISOString();
}
