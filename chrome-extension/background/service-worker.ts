import { NativeMessagingBridge } from "../bridge/native-messaging.js";
import {
  formatIstTimestamp,
  isOfficialIrctcUrl,
  type BridgeCommandStatus,
  type ExtensionBridgeMessage,
  type FieldVerificationResult,
  type IrctcPageState,
  type NativeHostResponse,
} from "../shared/types.js";

const bridge = new NativeMessagingBridge();
const COMMAND_EXEC_TIMEOUT_MS = 10_000;
const HEARTBEAT_INTERVAL_MS = 2_000;
const executedCommandIds = new Set<string>();
let heartbeatTimer: ReturnType<typeof setInterval> | null = null;

function ensureHeartbeat(): void {
  if (heartbeatTimer !== null) return;
  heartbeatTimer = setInterval(() => {
    if (bridge.getStatus().status !== "connected") return;
    bridge.send({
      requestId: crypto.randomUUID(),
      timestampIst: formatIstTimestamp(),
      eventType: "Heartbeat",
      pageState: "UnknownPage",
      summary: "Extension bridge heartbeat",
    });
  }, HEARTBEAT_INTERVAL_MS);
}

function stopHeartbeat(): void {
  if (heartbeatTimer !== null) {
    clearInterval(heartbeatTimer);
    heartbeatTimer = null;
  }
}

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

async function sendTabMessageWithTimeout<T>(tabId: number, payload: unknown): Promise<T> {
  return await Promise.race([
    chrome.tabs.sendMessage(tabId, payload) as Promise<T>,
    new Promise<T>((_resolve, reject) => {
      setTimeout(() => reject(new Error("Tab command execution timed out.")), COMMAND_EXEC_TIMEOUT_MS);
    }),
  ]);
}

function classifyFieldResults(fieldResults: FieldVerificationResult[]): {
  status: BridgeCommandStatus;
  summary: string;
} {
  if (fieldResults.length === 0) {
    return { status: "failed", summary: "No verifiable DOM fields were returned." };
  }
  const matched = fieldResults.filter((f) => f.matched).length;
  if (matched === fieldResults.length) {
    return {
      status: "succeeded",
      summary: `All ${matched}/${fieldResults.length} fields filled and verified.`,
    };
  }
  if (matched > 0) {
    const failedNames = fieldResults
      .filter((f) => !f.matched)
      .map((f) => f.field)
      .join(", ");
    return {
      status: "partiallySucceeded",
      summary: `${matched}/${fieldResults.length} fields verified; manual check needed for: ${failedNames}.`,
    };
  }
  return {
    status: "failed",
    summary: "All target fields failed verification on the current IRCTC page.",
  };
}

async function executePendingCommand(cmd: NonNullable<NativeHostResponse["pendingCommand"]>): Promise<void> {
  if (executedCommandIds.has(cmd.commandId)) {
    return;
  }
  executedCommandIds.add(cmd.commandId);

  bridge.send({
    requestId: crypto.randomUUID(),
    timestampIst: formatIstTimestamp(),
    eventType: "CommandAck",
    pageState: "UnknownPage",
    commandId: cmd.commandId,
    commandStatus: "executing",
    summary: `Executing ${cmd.commandType} in Chrome…`,
  });

  const tab = await queryActiveIrctcTab();
  if (!tab?.id) {
    const msg = "No active https://www.irctc.co.in/* tab found in Chrome.";
    bridge.send({
      requestId: crypto.randomUUID(),
      timestampIst: formatIstTimestamp(),
      eventType: "CommandResult",
      pageState: "UnknownPage",
      commandId: cmd.commandId,
      commandStatus: "failed",
      summary: msg,
      fieldResults: [],
    });
    await saveSummary({ prepStatus: msg, lastError: msg });
    return;
  }

  try {
    const stateCheck = await sendTabMessageWithTimeout<{
      ok: boolean;
      snapshot?: { state: IrctcPageState; reason: string };
    }>(tab.id, { type: "CHECK_PAGE_STATE" });
    const currentState: IrctcPageState = stateCheck?.snapshot?.state ?? "UnknownPage";

    if (cmd.commandType === "PrepareJourney" && cmd.journeyPrep) {
      const allowed =
        currentState === "JourneySearchPage" ||
        currentState === "Authenticated" ||
        currentState === "IRCTCPageDetected";
      if (!allowed) {
        const reason = `Wrong IRCTC page state (${currentState}): open the train-search page before preparing journey.`;
        bridge.send({
          requestId: crypto.randomUUID(),
          timestampIst: formatIstTimestamp(),
          eventType: "CommandResult",
          pageState: currentState,
          commandId: cmd.commandId,
          commandStatus: "failed",
          summary: reason,
          fieldResults: [],
        });
        await saveSummary({ pageState: currentState, prepStatus: reason });
        return;
      }

      const result = await sendTabMessageWithTimeout<{
        ok: boolean;
        fieldResults?: FieldVerificationResult[];
      }>(tab.id, { type: "FILL_JOURNEY", payload: cmd.journeyPrep });
      const fieldResults = result?.fieldResults ?? [];
      const classified = classifyFieldResults(fieldResults);
      bridge.send({
        requestId: crypto.randomUUID(),
        timestampIst: formatIstTimestamp(),
        eventType: "CommandResult",
        pageState: currentState,
        commandId: cmd.commandId,
        commandStatus: classified.status,
        fieldResults,
        summary: classified.summary,
      });
      await saveSummary({
        pageState: currentState,
        prepStatus: classified.summary,
        lastCommunicationIst: formatIstTimestamp(),
      });
    } else if (cmd.commandType === "PreparePassengers" && cmd.passengerPrep) {
      if (currentState !== "PassengerDetailsPage") {
        const reason = `Wrong IRCTC page state (${currentState}): navigate to PassengerDetailsPage before preparing passengers.`;
        bridge.send({
          requestId: crypto.randomUUID(),
          timestampIst: formatIstTimestamp(),
          eventType: "CommandResult",
          pageState: currentState,
          commandId: cmd.commandId,
          commandStatus: "failed",
          summary: reason,
          fieldResults: [],
        });
        await saveSummary({ pageState: currentState, prepStatus: reason });
        return;
      }

      const result = await sendTabMessageWithTimeout<{
        ok: boolean;
        fieldResults?: FieldVerificationResult[];
      }>(tab.id, { type: "FILL_PASSENGERS", payload: cmd.passengerPrep });
      const fieldResults = result?.fieldResults ?? [];
      const classified = classifyFieldResults(fieldResults);
      bridge.send({
        requestId: crypto.randomUUID(),
        timestampIst: formatIstTimestamp(),
        eventType: "CommandResult",
        pageState: currentState,
        commandId: cmd.commandId,
        commandStatus: classified.status,
        fieldResults,
        summary: classified.summary,
      });
      await saveSummary({
        pageState: currentState,
        prepStatus: classified.summary,
        lastCommunicationIst: formatIstTimestamp(),
      });
    }
  } catch (err) {
    const reason = `Extension command failed: ${String(err)}`;
    bridge.send({
      requestId: crypto.randomUUID(),
      timestampIst: formatIstTimestamp(),
      eventType: "CommandResult",
      pageState: "UnknownPage",
      commandId: cmd.commandId,
      commandStatus: "failed",
      summary: reason,
      fieldResults: [],
    });
    await saveSummary({ prepStatus: reason, lastError: reason });
  }
}

bridge.onStatusChange((status, err) => {
  if (status === "connected") {
    ensureHeartbeat();
  } else if (status === "disconnected" || status === "error") {
    stopHeartbeat();
  }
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

  if (resp.pendingCommand) {
    void executePendingCommand(resp.pendingCommand);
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
      ensureHeartbeat();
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
    stopHeartbeat();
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
      const res = await sendTabMessageWithTimeout<{
        ok: boolean;
        snapshot?: { state: IrctcPageState; reason: string };
      }>(tab.id, { type: "CHECK_PAGE_STATE" });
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
