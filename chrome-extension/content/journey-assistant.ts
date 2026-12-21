import type { FieldVerificationResult, JourneyPrepPayload } from "../shared/types.js";
import { IRCTC_SELECTORS } from "./selectors.js";

function setInputValueAndNotify(el: HTMLInputElement | HTMLSelectElement, value: string): void {
  el.focus();
  el.value = value;
  el.dispatchEvent(new Event("input", { bubbles: true }));
  el.dispatchEvent(new Event("change", { bubbles: true }));
}

/**
 * Assists with permitted journey search fields on the visible IRCTC UI.
 * Never submits forms or calls undocumented APIs; leaves unidentified fields
 * untouched and verifies visible values after setting them.
 */
export function fillAndVerifyJourneyFields(
  doc: Document,
  payload: JourneyPrepPayload
): FieldVerificationResult[] {
  const results: FieldVerificationResult[] = [];

  const fromEl = doc.querySelector(IRCTC_SELECTORS.fromInput) as HTMLInputElement | null;
  if (fromEl) {
    setInputValueAndNotify(fromEl, payload.fromStation.trim().toUpperCase());
    const matched = fromEl.value.trim().toUpperCase().includes(payload.fromStation.trim().toUpperCase());
    results.push({
      field: "fromStation",
      matched,
      reason: matched ? undefined : "Visible From field did not retain expected station code.",
    });
  } else {
    results.push({
      field: "fromStation",
      matched: false,
      reason: "From station input control not found on current page.",
    });
  }

  const toEl = doc.querySelector(IRCTC_SELECTORS.toInput) as HTMLInputElement | null;
  if (toEl) {
    setInputValueAndNotify(toEl, payload.toStation.trim().toUpperCase());
    const matched = toEl.value.trim().toUpperCase().includes(payload.toStation.trim().toUpperCase());
    results.push({
      field: "toStation",
      matched,
      reason: matched ? undefined : "Visible To field did not retain expected station code.",
    });
  } else {
    results.push({
      field: "toStation",
      matched: false,
      reason: "To station input control not found on current page.",
    });
  }

  const dateEl = doc.querySelector(IRCTC_SELECTORS.journeyDateInput) as HTMLInputElement | null;
  if (dateEl) {
    setInputValueAndNotify(dateEl, payload.journeyDate.trim());
    const matched = dateEl.value.trim() === payload.journeyDate.trim();
    results.push({
      field: "journeyDate",
      matched,
      reason: matched ? undefined : "Visible journey date field did not match.",
    });
  } else {
    results.push({
      field: "journeyDate",
      matched: false,
      reason: "Journey date input control not found on current page.",
    });
  }

  const classEl = doc.querySelector(IRCTC_SELECTORS.travelClassSelect) as HTMLSelectElement | null;
  if (classEl && "value" in classEl) {
    setInputValueAndNotify(classEl, payload.travelClass.trim());
    const matched = classEl.value.trim() === payload.travelClass.trim();
    results.push({
      field: "travelClass",
      matched,
      reason: matched ? undefined : "Select travel class manually in dropdown.",
    });
  } else {
    results.push({
      field: "travelClass",
      matched: false,
      reason: "Travel class selector not found or requires manual dropdown click.",
    });
  }

  return results;
}
