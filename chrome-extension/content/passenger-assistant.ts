import {
  MAX_TATKAL_PASSENGERS,
  type FieldVerificationResult,
  type PassengerPrepItem,
  type PassengerPrepPayload,
} from "../shared/types.js";
import { IRCTC_SELECTORS } from "./selectors.js";

function validatePassengerItem(p: PassengerPrepItem): string | null {
  if (!p.name || !p.name.trim()) return "Missing passenger name.";
  if (!Number.isInteger(p.age) || p.age < 1 || p.age > 120) return "Invalid passenger age.";
  return null;
}

function setField(el: HTMLInputElement | HTMLSelectElement, val: string): void {
  el.focus();
  el.value = val;
  el.dispatchEvent(new Event("input", { bubbles: true }));
  el.dispatchEvent(new Event("change", { bubbles: true }));
}

/**
 * Assists with permitted passenger fields on the visible IRCTC passenger page.
 * Enforces the 4-passenger Tatkal limit, never invents missing data, never
 * modifies saved records, and verifies visible values after filling.
 */
export function fillAndVerifyPassengerFields(
  doc: Document,
  payload: PassengerPrepPayload
): FieldVerificationResult[] {
  if (payload.passengers.length === 0) {
    return [{ field: "passengers", matched: false, reason: "No passengers provided." }];
  }
  if (payload.passengers.length > MAX_TATKAL_PASSENGERS) {
    return [
      {
        field: "passengers",
        matched: false,
        reason: `Tatkal allows at most ${MAX_TATKAL_PASSENGERS} passengers per PNR.`,
      },
    ];
  }

  for (let i = 0; i < payload.passengers.length; i++) {
    const err = validatePassengerItem(payload.passengers[i]);
    if (err) {
      return [{ field: `passenger[${i}]`, matched: false, reason: err }];
    }
  }

  const rows = Array.from(doc.querySelectorAll(IRCTC_SELECTORS.passengerRows));
  const results: FieldVerificationResult[] = [];

  payload.passengers.forEach((p, idx) => {
    const row = rows[idx];
    if (!row) {
      results.push({
        field: `passenger[${idx}]`,
        matched: false,
        reason: `Visible passenger row ${idx + 1} not found; add row on IRCTC first.`,
      });
      return;
    }

    const nameEl = row.querySelector(IRCTC_SELECTORS.passengerNameInput) as HTMLInputElement | null;
    if (nameEl) {
      setField(nameEl, p.name.trim());
      results.push({
        field: `passenger[${idx}].name`,
        matched: nameEl.value.trim() === p.name.trim(),
        reason: nameEl.value.trim() === p.name.trim() ? undefined : "Name value did not stick.",
      });
    } else {
      results.push({
        field: `passenger[${idx}].name`,
        matched: false,
        reason: "Name input not found.",
      });
    }

    const ageEl = row.querySelector(IRCTC_SELECTORS.passengerAgeInput) as HTMLInputElement | null;
    if (ageEl) {
      setField(ageEl, String(p.age));
      results.push({
        field: `passenger[${idx}].age`,
        matched: ageEl.value.trim() === String(p.age),
        reason: ageEl.value.trim() === String(p.age) ? undefined : "Age value did not stick.",
      });
    } else {
      results.push({
        field: `passenger[${idx}].age`,
        matched: false,
        reason: "Age input not found.",
      });
    }

    const genderEl = row.querySelector(
      IRCTC_SELECTORS.passengerGenderSelect
    ) as HTMLSelectElement | null;
    if (genderEl) {
      setField(genderEl, p.gender);
      results.push({
        field: `passenger[${idx}].gender`,
        matched: genderEl.value === p.gender,
        reason: genderEl.value === p.gender ? undefined : "Gender requires manual selection.",
      });
    }

    const berthEl = row.querySelector(
      IRCTC_SELECTORS.passengerBerthSelect
    ) as HTMLSelectElement | null;
    if (berthEl && p.berth.trim()) {
      setField(berthEl, p.berth.trim());
      results.push({
        field: `passenger[${idx}].berth`,
        matched: berthEl.value === p.berth.trim(),
        reason:
          berthEl.value === p.berth.trim() ? undefined : "Berth preference requires manual check.",
      });
    }
  });

  return results;
}
