declare namespace chrome {
  namespace runtime {
    interface Port {
      onMessage: { addListener(cb: (message: unknown) => void): void };
      onDisconnect: { addListener(cb: () => void): void };
      postMessage(message: unknown): void;
      disconnect(): void;
    }

    const lastError: { message?: string } | undefined;

    function connectNative(application: string): Port;
    function sendMessage(message: unknown): Promise<any>;
    const onMessage: {
      addListener(
        cb: (
          message: any,
          sender: unknown,
          sendResponse: (response?: unknown) => void
        ) => boolean | void
      ): void;
    };
  }

  namespace storage {
    const local: {
      get(keys: string): Promise<Record<string, any>>;
      set(items: Record<string, unknown>): Promise<void>;
    };
  }

  namespace tabs {
    interface Tab {
      id?: number;
      url?: string;
    }
    function query(queryInfo: { active: boolean; currentWindow: boolean }): Promise<Tab[]>;
    function sendMessage(tabId: number, message: unknown): Promise<any>;
  }
}
