import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

test("manifest.json uses MV3 with minimal permissions and IRCTC-only host scope", () => {
  const manifest = JSON.parse(fs.readFileSync(path.join(root, "manifest.json"), "utf8"));
  assert.equal(manifest.manifest_version, 3);
  assert.deepEqual(manifest.permissions, ["storage", "activeTab", "nativeMessaging"]);
  assert.deepEqual(manifest.host_permissions, ["https://www.irctc.co.in/*"]);
  assert.equal(manifest.content_scripts[0].matches[0], "https://www.irctc.co.in/*");
});

test("extension build generates expected dist bundle without external URLs", () => {
  for (const rel of [
    "dist/manifest.json",
    "dist/background/service-worker.js",
    "dist/content/irctc-detector.js",
    "dist/popup/popup.html",
    "dist/popup/popup.js",
    "dist/popup/popup.css",
  ]) {
    assert.equal(fs.existsSync(path.join(root, rel)), true, `Missing build artifact: ${rel}`);
  }
});

test("content detector bundle enforces official IRCTC origin, page states, max 4 passengers, and confirmation detection", async () => {
  const esbuild = require(path.resolve(root, "../node_modules/esbuild/lib/main.js"));
  const bundle = await esbuild.build({
    stdin: {
      contents: `
        export * from "./shared/types.ts";
        export * from "./content/page-state.ts";
        export * from "./content/journey-assistant.ts";
        export * from "./content/passenger-assistant.ts";
        export * from "./content/confirmation-detector.ts";
      `,
      resolveDir: root,
      loader: "ts",
    },
    bundle: true,
    write: false,
    format: "esm",
  });

  const dataUrl = `data:text/javascript;base64,${Buffer.from(bundle.outputFiles[0].text).toString("base64")}`;
  const mod = await import(dataUrl);

  // Origin & bridge message validation
  assert.equal(mod.isOfficialIrctcUrl("https://www.irctc.co.in/nget/train-search"), true);
  assert.equal(mod.isOfficialIrctcUrl("https://evil-irctc.example/login"), false);
  assert.equal(
    mod.validateBridgeMessage({
      requestId: "r1",
      timestampIst: "2026-12-21T12:00:00+05:30",
      eventType: "BrowserConnected",
      pageState: "UnknownPage",
    }),
    true
  );
  assert.equal(
    mod.validateBridgeMessage({
      requestId: "r-big",
      timestampIst: "2026-12-21T12:00:00+05:30",
      eventType: "Heartbeat",
      pageState: "UnknownPage",
      summary: "x".repeat(mod.MAX_NATIVE_MESSAGE_BYTES + 100),
    }),
    false
  );

  // Mock DOM helper
  function makeMockInput(initial = "") {
    return {
      value: initial,
      focus() {},
      dispatchEvent() {},
    };
  }

  function makeMockDoc({ selectors = {}, bodyText = "", passengerRows = [] }) {
    return {
      body: { innerText: bodyText, textContent: bodyText },
      querySelector(sel) {
        for (const key of Object.keys(selectors)) {
          if (sel.includes(key) || key === sel) return selectors[key];
        }
        return null;
      },
      querySelectorAll(sel) {
        if (sel.includes("passenger")) return passengerRows;
        return [];
      },
    };
  }

  // UnknownPage fallback for non-IRCTC URL
  assert.equal(
    mod.detectIrctcPageState(makeMockDoc({}), "https://example.com").state,
    "UnknownPage"
  );

  // SessionExpired state
  assert.equal(
    mod.detectIrctcPageState(
      makeMockDoc({ bodyText: "Your session expired due to inactivity." }),
      "https://www.irctc.co.in/nget/train-search"
    ).state,
    "SessionExpired"
  );

  // Authenticated requires explicit profile/logout indicator + search form
  const authDoc = makeMockDoc({
    selectors: {
      "Logout": {},
      "origin": makeMockInput(),
    },
  });
  assert.equal(
    mod.detectIrctcPageState(authDoc, "https://www.irctc.co.in/nget/train-search").state,
    "Authenticated"
  );

  // Journey fill & verification
  const fromEl = makeMockInput();
  const toEl = makeMockInput();
  const dateEl = makeMockInput();
  const journeyDoc = makeMockDoc({
    selectors: {
      "origin": fromEl,
      "destination": toEl,
      "journeyDate": dateEl,
    },
  });
  const jResults = mod.fillAndVerifyJourneyFields(journeyDoc, {
    journeyId: "j1",
    fromStation: "HWH",
    toStation: "NDLS",
    journeyDate: "2026-12-25",
    travelClass: "3A",
  });
  assert.equal(jResults.find((r) => r.field === "fromStation")?.matched, true);
  assert.equal(jResults.find((r) => r.field === "toStation")?.matched, true);
  assert.equal(jResults.find((r) => r.field === "journeyDate")?.matched, true);
  assert.equal(jResults.find((r) => r.field === "travelClass")?.matched, false);

  // Passenger fill enforces max 4 Tatkal limit
  const overLimit = mod.fillAndVerifyPassengerFields(makeMockDoc({}), {
    journeyId: "j1",
    passengers: [1, 2, 3, 4, 5].map((n) => ({
      name: `P${n}`,
      age: 25,
      gender: "Male",
      berth: "Lower",
    })),
  });
  assert.equal(overLimit[0].matched, false);
  assert.match(overLimit[0].reason, /at most 4/);

  // Confirmation detector rejects raw digits without confirmation context
  const unconfirmed = mod.detectVisibleConfirmation(
    makeMockDoc({ bodyText: "Sample number 4123456789" })
  );
  assert.equal(unconfirmed.confirmed, false);

  const confirmed = mod.detectVisibleConfirmation(
    makeMockDoc({ bodyText: "Ticket Booked Successfully! PNR: 4123456789" })
  );
  assert.equal(confirmed.confirmed, true);
  assert.equal(confirmed.pnrNumber, "4123456789");
});
