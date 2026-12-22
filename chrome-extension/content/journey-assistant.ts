import type { FieldVerificationResult, JourneyPrepPayload } from "../shared/types.js";
import { IRCTC_SELECTORS } from "./selectors.js";

const SUPPORTED_CLASS_CODES = new Set(["1A", "2A", "3A", "3E", "CC", "SL", "FC", "2S"]);

const CLASS_FULL_LABELS: Record<string, string[]> = {
  "1A": ["AC FIRST CLASS (1A)", "FIRST AC (1A)"],
  "2A": ["AC 2 TIER (2A)"],
  "3A": ["AC 3 TIER (3A)"],
  "3E": ["AC 3 ECONOMY (3E)"],
  CC: ["AC CHAIR CAR (CC)"],
  SL: ["SLEEPER (SL)"],
  FC: ["FIRST CLASS (FC)"],
  "2S": ["SECOND SITTING (2S)"],
};

function setInputValueAndNotify(el: HTMLInputElement | HTMLSelectElement, value: string): void {
  el.focus();
  el.value = value;
  el.dispatchEvent(new Event("input", { bubbles: true }));
  el.dispatchEvent(new Event("change", { bubbles: true }));
}

function readElementText(el: Element | null | undefined): string {
  if (!el) return "";
  return ((el as HTMLElement).innerText ?? el.textContent ?? "").trim();
}

function isOptionDisabled(el: Element): boolean {
  const ariaDisabled = el.getAttribute?.("aria-disabled");
  if (ariaDisabled === "true") return true;
  const cls = el.className ?? "";
  return (
    typeof cls === "string" &&
    (cls.includes("p-disabled") || cls.includes("ui-state-disabled"))
  );
}

export function matchesClassOption(optionText: string, expectedCode: string): boolean {
  const code = expectedCode.trim().toUpperCase();
  if (!SUPPORTED_CLASS_CODES.has(code)) return false;
  const upper = optionText.trim().toUpperCase();
  if (!upper) return false;
  if (upper === code || upper.includes(`(${code})`)) return true;
  const known = CLASS_FULL_LABELS[code] ?? [];
  if (known.some((label) => upper === label)) return true;
  return new RegExp(`\\b${code}\\b`).test(upper);
}

export function matchesQuotaOption(optionText: string, expectedQuota: string): boolean {
  const target = expectedQuota.trim().toUpperCase();
  const upper = optionText.trim().toUpperCase();
  if (!upper || !target) return false;

  if (target === "TATKAL" || target === "TQ") {
    if (upper.includes("PREMIUM")) return false;
    return upper === "TATKAL" || upper.includes("TATKAL") || upper === "TQ" || upper.includes("(TQ)");
  }

  return upper === target || upper.includes(`(${target})`);
}

function findDropdownTrigger(container: Element): HTMLElement | null {
  return (
    (container.querySelector?.(".p-dropdown-trigger, .ui-dropdown-trigger") as HTMLElement | null) ??
    (container.querySelector?.("[role='combobox']") as HTMLElement | null) ??
    (container.querySelector?.(".p-dropdown, .ui-dropdown") as HTMLElement | null) ??
    (container as HTMLElement)
  );
}

function findDropdownOptions(doc: Document, container: Element): Element[] {
  const scoped = Array.from(container.querySelectorAll?.(IRCTC_SELECTORS.dropdownOption) ?? []);
  if (scoped.length > 0) return scoped;
  return Array.from(doc.querySelectorAll?.(IRCTC_SELECTORS.dropdownOption) ?? []);
}

function readDropdownLabel(container: Element): string {
  const labelEl = container.querySelector?.(IRCTC_SELECTORS.dropdownLabel);
  if (labelEl) return readElementText(labelEl);
  if ("value" in container && typeof (container as HTMLSelectElement).value === "string") {
    return (container as HTMLSelectElement).value.trim();
  }
  return readElementText(container);
}

function selectDropdownCore(
  doc: Document,
  container: Element | null,
  field: string,
  expectedValue: string,
  matcher: (optionText: string, expected: string) => boolean,
  emptyLabel: string,
  skipTriggerClick = false
): FieldVerificationResult {
  if (!container) {
    return {
      field,
      matched: false,
      reason: `${emptyLabel} dropdown control not found on current page.`,
    };
  }

  // Native <select> fallback if present
  if (
    "tagName" in container &&
    typeof container.tagName === "string" &&
    container.tagName.toUpperCase() === "SELECT"
  ) {
    const selectEl = container as HTMLSelectElement;
    const options = Array.from(selectEl.querySelectorAll?.("option") ?? []);
    const matchedOpt = options.find((opt) =>
      matcher(readElementText(opt) || (opt as HTMLOptionElement).value, expectedValue)
    ) as HTMLOptionElement | undefined;
    if (!matchedOpt || matchedOpt.disabled) {
      return {
        field,
        matched: false,
        reason: `${emptyLabel} option '${expectedValue}' is unavailable in select control.`,
      };
    }
    setInputValueAndNotify(selectEl, matchedOpt.value);
    const verified = matcher(selectEl.value, expectedValue) || matcher(readElementText(matchedOpt), expectedValue);
    return {
      field,
      matched: verified,
      reason: verified ? undefined : `${emptyLabel} selection could not be verified.`,
    };
  }

  // PrimeNG <p-dropdown> interaction
  if (!skipTriggerClick) {
    const trigger = findDropdownTrigger(container);
    if (!trigger || typeof trigger.click !== "function") {
      return {
        field,
        matched: false,
        reason: `${emptyLabel} dropdown trigger could not be interacted with safely.`,
      };
    }

    trigger.click();
  }

  const options = findDropdownOptions(doc, container);
  if (options.length === 0) {
    return {
      field,
      matched: false,
      reason: `${emptyLabel} dropdown opened but no selectable options were found.`,
    };
  }

  const matchedOption = options.find((opt) => matcher(readElementText(opt), expectedValue));
  if (!matchedOption) {
    return {
      field,
      matched: false,
      reason: `${emptyLabel} option '${expectedValue}' is not available on this page.`,
    };
  }

  if (isOptionDisabled(matchedOption)) {
    return {
      field,
      matched: false,
      reason: `${emptyLabel} option '${expectedValue}' is currently disabled.`,
    };
  }

  if (typeof (matchedOption as HTMLElement).click !== "function") {
    return {
      field,
      matched: false,
      reason: `${emptyLabel} option element is not clickable.`,
    };
  }

  (matchedOption as HTMLElement).click();

  const selectedLabel = readDropdownLabel(container);
  const verified = matcher(selectedLabel, expectedValue);
  return {
    field,
    matched: verified,
    reason: verified
      ? undefined
      : `${emptyLabel} displayed value '${selectedLabel || "empty"}' did not match '${expectedValue}'.`,
  };
}

function fillStationAndDateFields(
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

  return results;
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
  const results = fillStationAndDateFields(doc, payload);

  const classCode = payload.travelClass.trim().toUpperCase();
  if (!SUPPORTED_CLASS_CODES.has(classCode)) {
    results.push({
      field: "travelClass",
      matched: false,
      reason: `Travel class '${payload.travelClass}' is not a supported Tatkal class.`,
    });
  } else {
    const classContainer = doc.querySelector(IRCTC_SELECTORS.travelClassDropdown);
    results.push(
      selectDropdownCore(
        doc,
        classContainer,
        "travelClass",
        classCode,
        matchesClassOption,
        "Travel class"
      )
    );
  }

  const targetQuota = (payload.quota ?? "TATKAL").trim().toUpperCase();
  const quotaContainer = doc.querySelector(IRCTC_SELECTORS.quotaDropdown);
  results.push(
    selectDropdownCore(
      doc,
      quotaContainer,
      "quota",
      targetQuota,
      matchesQuotaOption,
      "Quota"
    )
  );

  return results;
}

async function waitForDropdownOptions(doc: Document, container: Element): Promise<void> {
  for (let i = 0; i < 20; i++) {
    if (findDropdownOptions(doc, container).length > 0) return;
    await new Promise((r) => setTimeout(r, 15));
  }
}

/**
 * Async variant for live Angular/PrimeNG pages where clicking a `<p-dropdown>`
 * renders its option overlay on the next microtask/animation frame.
 */
export async function fillAndVerifyJourneyFieldsAsync(
  doc: Document,
  payload: JourneyPrepPayload
): Promise<FieldVerificationResult[]> {
  const results = fillStationAndDateFields(doc, payload);

  const classCode = payload.travelClass.trim().toUpperCase();
  if (!SUPPORTED_CLASS_CODES.has(classCode)) {
    results.push({
      field: "travelClass",
      matched: false,
      reason: `Travel class '${payload.travelClass}' is not a supported Tatkal class.`,
    });
  } else {
    const classContainer = doc.querySelector(IRCTC_SELECTORS.travelClassDropdown);
    const trigger = classContainer ? findDropdownTrigger(classContainer) : null;
    const opened = Boolean(trigger && typeof trigger.click === "function");
    if (opened && classContainer) {
      trigger!.click();
      await waitForDropdownOptions(doc, classContainer);
    }
    results.push(
      selectDropdownCore(
        doc,
        classContainer,
        "travelClass",
        classCode,
        matchesClassOption,
        "Travel class",
        opened
      )
    );
  }

  const targetQuota = (payload.quota ?? "TATKAL").trim().toUpperCase();
  const quotaContainer = doc.querySelector(IRCTC_SELECTORS.quotaDropdown);
  const quotaTrigger = quotaContainer ? findDropdownTrigger(quotaContainer) : null;
  const quotaOpened = Boolean(quotaTrigger && typeof quotaTrigger.click === "function");
  if (quotaOpened && quotaContainer) {
    quotaTrigger!.click();
    await waitForDropdownOptions(doc, quotaContainer);
  }
  results.push(
    selectDropdownCore(
      doc,
      quotaContainer,
      "quota",
      targetQuota,
      matchesQuotaOption,
      "Quota",
      quotaOpened
    )
  );

  return results;
}
