const $ = (id: string) => document.getElementById(id)!;

async function refreshPopup() {
  const res = await chrome.runtime.sendMessage({ type: "POPUP_GET_STATUS" });
  const s = res?.summary;
  if (!s) return;
  $("desktop-status").textContent = s.desktopStatus;
  $("desktop-badge").textContent = s.desktopStatus === "connected" ? "Connected" : s.desktopStatus;
  $("desktop-badge").className =
    s.desktopStatus === "connected" ? "badge connected" : "badge";
  $("page-status").textContent = s.pageState;
  $("prep-status").textContent = s.prepStatus;
  $("last-sync").textContent = s.lastCommunicationIst || "—";
  if (s.lastError) {
    $("troubleshoot").textContent = s.lastError;
  }
}

$("btn-connect").addEventListener("click", async () => {
  await chrome.runtime.sendMessage({ type: "POPUP_CONNECT" });
  await refreshPopup();
});

$("btn-disconnect").addEventListener("click", async () => {
  await chrome.runtime.sendMessage({ type: "POPUP_DISCONNECT" });
  await refreshPopup();
});

$("btn-check").addEventListener("click", async () => {
  const res = await chrome.runtime.sendMessage({ type: "POPUP_CHECK_PAGE" });
  if (!res?.ok && res?.error) {
    $("troubleshoot").textContent = res.error;
  }
  await refreshPopup();
});

$("btn-prep-journey").addEventListener("click", async () => {
  await chrome.runtime.sendMessage({ type: "POPUP_REQUEST_PREP", kind: "journey" });
  await refreshPopup();
});

$("btn-prep-passengers").addEventListener("click", async () => {
  await chrome.runtime.sendMessage({ type: "POPUP_REQUEST_PREP", kind: "passengers" });
  await refreshPopup();
});

void refreshPopup();
