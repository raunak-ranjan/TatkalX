import { isOfficialIrctcUrl, type IrctcPageState } from "../shared/types.js";
import { IRCTC_SELECTORS } from "./selectors.js";

export interface PageStateSnapshot {
  state: IrctcPageState;
  url: string;
  reason: string;
}

/**
 * Conservative IRCTC page-state detector using only URL origin/path and
 * visible accessible DOM elements. Never reads cookies, tokens, or password fields,
 * and never assumes Authenticated solely from the absence of a login dialog.
 */
export function detectIrctcPageState(doc: Document, currentUrl: string): PageStateSnapshot {
  if (!isOfficialIrctcUrl(currentUrl)) {
    return {
      state: "UnknownPage",
      url: currentUrl,
      reason: "URL is outside https://www.irctc.co.in/*.",
    };
  }

  const bodyText = (doc.body?.innerText ?? doc.body?.textContent ?? "").toLowerCase();
  const path = (() => {
    try {
      return new URL(currentUrl).pathname.toLowerCase();
    } catch {
      return "";
    }
  })();

  if (
    doc.querySelector(IRCTC_SELECTORS.sessionExpiredBanner) ||
    bodyText.includes("session expired") ||
    bodyText.includes("session timed out")
  ) {
    return {
      state: "SessionExpired",
      url: currentUrl,
      reason: "Visible session-expired message detected.",
    };
  }

  if (
    (doc.querySelector(IRCTC_SELECTORS.confirmationHeading) ||
      path.includes("booking-confirm")) &&
    (bodyText.includes("pnr") || bodyText.includes("booked"))
  ) {
    return {
      state: "BookingConfirmationPage",
      url: currentUrl,
      reason: "Visible booking confirmation container detected.",
    };
  }

  if (doc.querySelector(IRCTC_SELECTORS.paymentHeading) || path.includes("/payment")) {
    return {
      state: "PaymentPage",
      url: currentUrl,
      reason: "Payment page detected (user-controlled).",
    };
  }

  if (doc.querySelector(IRCTC_SELECTORS.reviewHeading) || path.includes("review")) {
    return {
      state: "BookingReviewPage",
      url: currentUrl,
      reason: "Booking review page detected.",
    };
  }

  if (doc.querySelector(IRCTC_SELECTORS.passengerRows) || path.includes("psgninput")) {
    return {
      state: "PassengerDetailsPage",
      url: currentUrl,
      reason: "Passenger details form detected.",
    };
  }

  if (doc.querySelector(IRCTC_SELECTORS.loginDialog)) {
    const needsAuth = bodyText.includes("otp") || bodyText.includes("captcha");
    return {
      state: needsAuth ? "AuthenticationRequired" : "LoginPage",
      url: currentUrl,
      reason: needsAuth
        ? "Visible login/CAPTCHA/OTP prompt detected."
        : "Visible IRCTC login form detected.",
    };
  }

  const hasLogout = Boolean(doc.querySelector(IRCTC_SELECTORS.logoutOrProfileButton));
  if (hasLogout && path.includes("train-search") && doc.querySelector(IRCTC_SELECTORS.fromInput)) {
    return {
      state: "Authenticated",
      url: currentUrl,
      reason: "Visible authenticated profile/logout indicator alongside train-search form.",
    };
  }

  if (doc.querySelector(IRCTC_SELECTORS.fromInput) && doc.querySelector(IRCTC_SELECTORS.toInput)) {
    return {
      state: "JourneySearchPage",
      url: currentUrl,
      reason: "Visible journey search form detected.",
    };
  }

  if (path.includes("/nget")) {
    return {
      state: "IRCTCPageDetected",
      url: currentUrl,
      reason: "Official IRCTC NGET page detected; specific sub-view uncertain.",
    };
  }

  return {
    state: "UnknownPage",
    url: currentUrl,
    reason: "Conservative fallback: could not reliably classify visible page state.",
  };
}
