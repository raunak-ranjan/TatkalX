import { formatIstTimestamp, isOfficialIrctcUrl, type BridgeEventType } from "../shared/types.js";
import { detectVisibleConfirmation } from "./confirmation-detector.js";
import { fillAndVerifyJourneyFieldsAsync } from "./journey-assistant.js";
import { detectIrctcPageState } from "./page-state.js";
import { fillAndVerifyPassengerFields } from "./passenger-assistant.js";

let lastEmittedKey = "";

function emitStateUpdate(): void {
  if (!isOfficialIrctcUrl(window.location.href)) return;
  const snapshot = detectIrctcPageState(document, window.location.href);
  const confirmation =
    snapshot.state === "BookingConfirmationPage"
      ? detectVisibleConfirmation(document)
      : { confirmed: false, pnrNumber: null, summary: "" };

  const key = `${snapshot.state}:${confirmation.pnrNumber ?? ""}`;
  if (key === lastEmittedKey) return;
  lastEmittedKey = key;

  let eventType: BridgeEventType = "IRCTCPageDetected";
  if (snapshot.state === "LoginPage" || snapshot.state === "AuthenticationRequired") {
    eventType = "LoginRequired";
  } else if (snapshot.state === "Authenticated") {
    eventType = "Authenticated";
  } else if (snapshot.state === "SessionExpired") {
    eventType = "SessionExpired";
  } else if (snapshot.state === "JourneySearchPage") {
    eventType = "JourneyPageDetected";
  } else if (snapshot.state === "BookingReviewPage") {
    eventType = "BookingReviewDetected";
  } else if (snapshot.state === "BookingConfirmationPage" && confirmation.confirmed) {
    eventType = confirmation.pnrNumber ? "PNRDetected" : "BookingConfirmationDetected";
  }

  void chrome.runtime.sendMessage({
    type: "CONTENT_STATE_EVENT",
    payload: {
      requestId: crypto.randomUUID(),
      timestampIst: formatIstTimestamp(),
      eventType,
      pageState: snapshot.state,
      pnrNumber: confirmation.pnrNumber ?? undefined,
      summary: snapshot.reason,
    },
  });
}

chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
  if (!isOfficialIrctcUrl(window.location.href)) {
    sendResponse({ ok: false, error: "Not an official IRCTC page." });
    return false;
  }

  if (msg?.type === "CHECK_PAGE_STATE") {
    const snap = detectIrctcPageState(document, window.location.href);
    sendResponse({ ok: true, snapshot: snap });
    return false;
  }

  if (msg?.type === "FILL_JOURNEY" && msg.payload) {
    void fillAndVerifyJourneyFieldsAsync(document, msg.payload).then((results) => {
      sendResponse({ ok: true, fieldResults: results });
    });
    return true;
  }

  if (msg?.type === "FILL_PASSENGERS" && msg.payload) {
    const results = fillAndVerifyPassengerFields(document, msg.payload);
    sendResponse({ ok: true, fieldResults: results });
    return false;
  }

  return false;
});

if (isOfficialIrctcUrl(window.location.href)) {
  emitStateUpdate();
  const observer = new MutationObserver(() => {
    emitStateUpdate();
  });
  observer.observe(document.documentElement, { childList: true, subtree: true });
}
