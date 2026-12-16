import type { Journey } from "./types";
const KEY = "tatkalx.journeys.v1";
export function loadJourneys(): Journey[] {
  try { const value = localStorage.getItem(KEY); return value ? JSON.parse(value) as Journey[] : []; }
  catch { return []; }
}
export function saveJourneys(items: Journey[]) { localStorage.setItem(KEY, JSON.stringify(items)); }
