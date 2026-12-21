import { IRCTC_SELECTORS } from "./selectors.js";

export interface VisibleConfirmationEvidence {
  confirmed: boolean;
  pnrNumber: string | null;
  summary: string;
}

export function isValidPnr(raw: string): boolean {
  return /^\d{10}$/.test(raw.trim());
}

/**
 * Detects visible booking confirmation evidence on the IRCTC confirmation page.
 * Never infers booking success from navigation or button clicks alone.
 */
export function detectVisibleConfirmation(doc: Document): VisibleConfirmationEvidence {
  const container = doc.querySelector(IRCTC_SELECTORS.confirmationHeading) ?? doc.body;
  const text = (container?.textContent ?? "").trim();
  const lower = text.toLowerCase();

  const hasSuccessWord =
    lower.includes("booked") ||
    lower.includes("confirmed") ||
    lower.includes("booking success") ||
    lower.includes("transaction id");
  const hasPnrLabel = lower.includes("pnr");

  if (!hasSuccessWord || !hasPnrLabel) {
    return {
      confirmed: false,
      pnrNumber: null,
      summary: "No visible booking confirmation evidence detected.",
    };
  }

  const match = text.match(/\b(\d{10})\b/);
  if (!match || !isValidPnr(match[1])) {
    return {
      confirmed: false,
      pnrNumber: null,
      summary: "Confirmation text found without a valid 10-digit PNR.",
    };
  }

  return {
    confirmed: true,
    pnrNumber: match[1],
    summary: `Visible booking confirmation detected with PNR ${match[1]}.`,
  };
}
