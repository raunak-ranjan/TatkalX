import {
  NATIVE_HOST_NAME,
  validateBridgeMessage,
  type ExtensionBridgeMessage,
  type NativeHostResponse,
} from "../shared/types.js";

export type BridgeConnectionStatus = "connected" | "connecting" | "disconnected" | "error";

export class NativeMessagingBridge {
  private port: chrome.runtime.Port | null = null;
  private status: BridgeConnectionStatus = "disconnected";
  private lastError = "";
  private retryCount = 0;
  private readonly maxRetries = 3;
  private onMessageCb: ((resp: NativeHostResponse) => void) | null = null;
  private onStatusCb: ((status: BridgeConnectionStatus, err?: string) => void) | null = null;

  onResponse(cb: (resp: NativeHostResponse) => void): void {
    this.onMessageCb = cb;
  }

  onStatusChange(cb: (status: BridgeConnectionStatus, err?: string) => void): void {
    this.onStatusCb = cb;
  }

  getStatus(): { status: BridgeConnectionStatus; lastError: string } {
    return { status: this.status, lastError: this.lastError };
  }

  connect(): boolean {
    if (this.port) return true;
    this.setStatus("connecting");
    try {
      const port = chrome.runtime.connectNative(NATIVE_HOST_NAME);
      port.onMessage.addListener((raw: unknown) => {
        if (!raw || typeof raw !== "object") return;
        this.retryCount = 0;
        this.setStatus("connected");
        this.onMessageCb?.(raw as NativeHostResponse);
      });
      port.onDisconnect.addListener(() => {
        const err = chrome.runtime.lastError?.message ?? "Native messaging host disconnected.";
        this.port = null;
        this.setStatus("disconnected", err);
      });
      this.port = port;
      this.setStatus("connected");
      return true;
    } catch (err) {
      this.port = null;
      this.setStatus("error", String(err));
      return false;
    }
  }

  disconnect(): void {
    if (this.port) {
      try {
        this.port.disconnect();
      } catch {
        // ignore close errors
      }
      this.port = null;
    }
    this.setStatus("disconnected");
  }

  send(msg: ExtensionBridgeMessage): boolean {
    if (!validateBridgeMessage(msg)) {
      this.lastError = "Rejected invalid or oversized bridge message.";
      return false;
    }
    if (!this.port && this.retryCount < this.maxRetries) {
      this.retryCount += 1;
      this.connect();
    }
    if (!this.port) {
      return false;
    }
    try {
      this.port.postMessage(msg);
      return true;
    } catch (err) {
      this.port = null;
      this.setStatus("error", String(err));
      return false;
    }
  }

  private setStatus(next: BridgeConnectionStatus, err = ""): void {
    this.status = next;
    if (err) this.lastError = err;
    this.onStatusCb?.(next, err || undefined);
  }
}
