import { NativeMessagingBridge } from "../bridge/native-messaging.js";
import {
  formatIstTimestamp,
  isOfficialIrctcUrl,
  type ExtensionBridgeMessage,
  type IrctcPageState,
  type NativeHostResponse,
} from "../shared/types.js";

const bridge = new NativeMessagingBridge();

interface StoredBridgeSummary {
  desktopStatus: string;
  pageState: IrctcPageState;
  prepStatus: string;
  lastCommunicationIst: string;
  lastError: string;
}

const DEFAULT_SUMMARY: StoredBridgeSummary = {
  desktopStatus: "disconnected",
  pageState: "UnknownPage",
  prepStatus: "Idle",
  lastCommunicationIst: "",
  lastError: "",
};

async function saveSummary(patch: Partial<StoredBridgeSummary>): Promise<StoredBridgeSummary> {
  const existing = await chrome.storage.local.get("tatkalxBridgeSummary");
  const next: StoredBridgeSummary = {
    ...DEFAULT_SUMMARY,
    ...(existing.tatkalxBridgeSummary ?? {}),
    ...patch,
  };
  await chrome.storage.local.set({ tatkalxBridgeSummary: next });
  return next;
}

async function queryActiveIrctcTab(): Promise<chrome.tabs.Tab | null> {
  const tabs = await chrome.tabs.query({ active: true, currentWindow: true });
  const tab = tabs[0];
  if (!tab?.id || !tab.url || !isOfficialIrctcUrl(tab.url)) {
    return null;
  }
  return tab;
}

bridge.onStatusChange((status, err) => {
  void saveSummary({
    desktopStatus: status,
    lastError: err ?? "",
  });
});

bridge.onResponse((resp: NativeHostResponse) => {
  void saveSummary({
    desktopStatus: resp.ok ? "connected" : "error",
    lastCommunicationIst: formatIstTimestamp(),
    lastError: resp.error ?? "",
  });

  if (resp.pendingCommand?.commandType === "PrepareJourney" && resp.pendingCommand.journeyPrep) {
    void (async () => {
      const tab = await queryActiveIrctcTab();
      if (!tab?.id) return;
      const result = await chrome.tabs.sendMessage(tab.id, {
        type: "FILL_JOURNEY",
        payload: resp.pendingCommand?.journeyPrep,
      });
      const fieldResults = result?.fieldResults ?? [];
      const allMatched =
        fieldResults.length > 0 && fieldResults.every((f: { matched: boolean }) => f.matched);
      bridge.send({
        requestId: crypto.randomUUID(),
        timestampIst: formatIstTimestamp(),
        eventType: allMatched ? "JourneyFieldsPrepared" : "FieldVerificationFailed",
        pageState: "JourneySearchPage",
        fieldResults,
        summary: allMatched
          ? "Journey search fields filled and verified."
          : "One or more journey fields require manual completion.",
      });
      await saveSummary({
        prepStatus: allMatched ? "Journey fields prepared" : "Manual journey review needed",
        lastCommunicationIst: formatIstTimestamp(),
      });
    })();
  }

  if (
    resp.pendingCommand?.commandType === "PreparePassengers" &&
    resp.pendingCommand.passengerPrep
  ) {
    void (async () => {
      const tab = await queryActiveIrctcTab();
      if (!tab?.id) return;
      const result = await chrome.tabs.sendMessage(tab.id, {
        type: "FILL_PASSENGERS",
        payload: resp.pendingCommand?.passengerPrep,
      });
      const fieldResults = result?.fieldResults ?? [];
      const allMatched =
        fieldResults.length > 0 && fieldResults.every((f: { matched: boolean }) => f.matched);
      bridge.send({
        requestId: crypto.randomUUID(),
        timestampIst: formatIstTimestamp(),
        eventType: allMatched ? "PassengerFieldsPrepared" : "FieldVerificationFailed",
        pageState: "PassengerDetailsPage",
        fieldResults,
        summary: allMatched
          ? "Permitted passenger fields filled and verified."
          : "One or more passenger fields require manual completion.",
      });
      await saveSummary({
        prepStatus: allMatched ? "Passenger fields prepared" : "Manual passenger review needed",
        lastCommunicationIst: formatIstTimestamp(),
      });
    })();
  }
});

chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
  if (msg?.type === "CONTENT_STATE_EVENT" && msg.payload) {
    const ev = msg.payload as ExtensionBridgeMessage;
    const sent = bridge.send(ev);
    void saveSummary({
      pageState: ev.pageState,
      lastCommunicationIst: sent ? ev.timestampIst : "",
      desktopStatus: sent ? "connected" : bridge.getStatus().status,
    });
    sendResponse({ ok: sent });
    return false;
  }

  if (msg?.type === "POPUP_GET_STATUS") {
    void chrome.storage.local.get("tatkalxBridgeSummary").then((res) => {
      sendResponse({
        ok: true,
        summary: { ...DEFAULT_SUMMARY, ...(res.tatkalxBridgeSummary ?? {}) },
      });
    });
    return true;
  }

  if (msg?.type === "POPUP_CONNECT") {
    const ok = bridge.connect();
    if (ok) {
      bridge.send({
        requestId: crypto.randomUUID(),
        timestampIst: formatIstTimestamp(),
        eventType: "BrowserConnected",
        pageState: "UnknownPage",
        summary: "Chrome Companion connected to TatkalX native bridge.",
      });
    }
    sendResponse({ ok, status: bridge.getStatus() });
    return false;
  }

  if (msg?.type === "POPUP_DISCONNECT") {
    bridge.send({
      requestId: crypto.randomUUID(),
      timestampIst: formatIstTimestamp(),
      eventType: "ExtensionDisconnected",
      pageState: "UnknownPage",
      summary: "Extension disconnected by user.",
    });
    bridge.disconnect();
    sendResponse({ ok: true });
    return false;
  }

  if (msg?.type === "POPUP_CHECK_PAGE") {
    void queryActiveIrctcTab().then(async (tab) => {
      if (!tab?.id) {
        sendResponse({
          ok: false,
          error: "Open https://www.irctc.co.in/* in the active tab first.",
        });
        return;
      }
      const res = await chrome.tabs.sendMessage(tab.id, { type: "CHECK_PAGE_STATE" });
      if (res?.snapshot) {
        await saveSummary({ pageState: res.snapshot.state });
      }
      sendResponse({ ok: true, snapshot: res?.snapshot });
    });
    return true;
  }

  if (msg?.type === "POPUP_REQUEST_PREP") {
    const commandLabel =
      msg.kind === "passengers"
        ? "Requested passenger preparation from TatkalX desktop."
        : "Requested journey preparation from TatkalX desktop.";
    const sent = bridge.send({
      requestId: crypto.randomUUID(),
      timestampIst: formatIstTimestamp(),
      eventType: msg.kind === "passengers" ? "IRCTCPageDetected" : "JourneyPageDetected",
      pageState: msg.kind === "passengers" ? "PassengerDetailsPage" : "JourneySearchPage",
      summary: commandLabel,
    });
    void saveSummary({
      prepStatus: sent ? commandLabel : "Connect to TatkalX desktop first",
      lastCommunicationIst: sent ? formatIstTimestamp() : "",
    });
    sendResponse({ ok: sent });
    return false;
  }

  return false;
});
