/**
 * Centralized, documented IRCTC visible DOM selectors.
 * Kept strictly to public visible form controls and confirmation headings;
 * never targets password values, cookies, or private session tokens.
 */
export const IRCTC_SELECTORS = {
  // Login & session indicators (visible UI only; password values are never read)
  loginDialog: "app-login, .login-modal, input[formcontrolname='userid']",
  logoutOrProfileButton: "a[aria-label*='Logout'], button[aria-label*='Logout'], .user-profile, app-header a[href*='logout']",
  sessionExpiredBanner: ".session-expired, app-session-timeout",

  // Journey search form controls
  fromInput: "p-autocomplete[formcontrolname='origin'] input, input[aria-label*='From'], input[placeholder*='From']",
  toInput: "p-autocomplete[formcontrolname='destination'] input, input[aria-label*='To'], input[placeholder*='To']",
  journeyDateInput: "p-calendar[formcontrolname='journeyDate'] input, input[placeholder*='DD/MM/YYYY']",
  travelClassSelect: "p-dropdown[formcontrolname='journeyClass'], select[formcontrolname='journeyClass']",

  // Passenger details form controls (up to 4 passengers)
  passengerRows: "app-passenger, .passenger-row, [data-tatkalx-passenger-row]",
  passengerNameInput: "input[placeholder*='Passenger Name'], input[formcontrolname='passengerName']",
  passengerAgeInput: "input[placeholder*='Age'], input[formcontrolname='passengerAge']",
  passengerGenderSelect: "select[formcontrolname='passengerGender']",
  passengerBerthSelect: "select[formcontrolname='passengerBerthChoice']",

  // Review, Payment, and Booking Confirmation containers
  reviewHeading: "app-review-booking, .review-booking-container",
  paymentHeading: "app-payment, .payment-container",
  confirmationHeading: "app-booking-confirm, .booking-confirmation, .pnr-details",
} as const;
