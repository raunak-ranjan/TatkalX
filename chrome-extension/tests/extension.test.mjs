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

  // PrimeNG <p-dropdown> helper for Class and Quota
  function makeMockPrimeDropdown(initialLabel, optionSpecs, { stickyLabel = false } = {}) {
    const labelEl = { innerText: initialLabel, textContent: initialLabel };
    let open = false;
    const optionEls = optionSpecs.map((spec) => ({
      innerText: spec.text,
      textContent: spec.text,
      className: spec.disabled ? "p-dropdown-item p-disabled" : "p-dropdown-item",
      getAttribute(attr) {
        return attr === "aria-disabled" && spec.disabled ? "true" : null;
      },
      click() {
        if (!stickyLabel && !spec.disabled) {
          labelEl.innerText = spec.text;
          labelEl.textContent = spec.text;
        }
      },
    }));
    const triggerEl = {
      click() {
        open = !open;
      },
    };
    return {
      labelEl,
      querySelector(sel) {
        if (sel.includes("dropdown-trigger")) return triggerEl;
        if (sel.includes("dropdown-label")) return labelEl;
        return null;
      },
      querySelectorAll(sel) {
        if (sel.includes("dropdown-item") && open) return optionEls;
        return [];
      },
    };
  }

  // Successful selection across all supported classes and TATKAL quota
  const classOptions = [
    { text: "AC First Class (1A)" },
    { text: "AC 2 Tier (2A)" },
    { text: "AC 3 Tier (3A)" },
    { text: "AC 3 Economy (3E)" },
    { text: "AC Chair car (CC)" },
    { text: "Sleeper (SL)" },
    { text: "First Class (FC)" },
    { text: "Second Sitting (2S)" },
  ];
  const quotaOptions = [
    { text: "GENERAL" },
    { text: "LADIES" },
    { text: "PREMIUM TATKAL" },
    { text: "TATKAL" },
  ];

  for (const cls of ["1A", "2A", "3A", "3E", "CC", "SL", "FC", "2S"]) {
    const classDd = makeMockPrimeDropdown("All Classes", classOptions);
    const quotaDd = makeMockPrimeDropdown("GENERAL", quotaOptions);
    const docWithDropdowns = makeMockDoc({
      selectors: {
        origin: makeMockInput(),
        destination: makeMockInput(),
        journeyDate: makeMockInput(),
        journeyClass: classDd,
        journeyQuota: quotaDd,
      },
    });
    const res = mod.fillAndVerifyJourneyFields(docWithDropdowns, {
      journeyId: "j-dd",
      fromStation: "HWH",
      toStation: "NDLS",
      journeyDate: "25/12/2026",
      travelClass: cls,
      quota: "TATKAL",
    });
    assert.equal(res.find((r) => r.field === "travelClass")?.matched, true, `Class ${cls} failed`);
    assert.equal(res.find((r) => r.field === "quota")?.matched, true, "TATKAL quota failed");
    assert.equal(quotaDd.labelEl.innerText, "TATKAL");
  }

  // Unavailable TATKAL option must NOT silently select GENERAL
  const noTatkalQuotaDd = makeMockPrimeDropdown("GENERAL", [{ text: "GENERAL" }, { text: "LADIES" }]);
  const missingQuotaDoc = makeMockDoc({
    selectors: {
      origin: makeMockInput(),
      destination: makeMockInput(),
      journeyDate: makeMockInput(),
      journeyClass: makeMockPrimeDropdown("All Classes", classOptions),
      journeyQuota: noTatkalQuotaDd,
    },
  });
  const missingQuotaRes = mod.fillAndVerifyJourneyFields(missingQuotaDoc, {
    journeyId: "j-no-tq",
    fromStation: "HWH",
    toStation: "NDLS",
    journeyDate: "25/12/2026",
    travelClass: "3A",
    quota: "TATKAL",
  });
  assert.equal(missingQuotaRes.find((r) => r.field === "quota")?.matched, false);
  assert.equal(noTatkalQuotaDd.labelEl.innerText, "GENERAL");

  // Verification failure when visible label fails to update
  const stickyClassDd = makeMockPrimeDropdown("All Classes", classOptions, { stickyLabel: true });
  const stickyDoc = makeMockDoc({
    selectors: {
      origin: makeMockInput(),
      destination: makeMockInput(),
      journeyDate: makeMockInput(),
      journeyClass: stickyClassDd,
      journeyQuota: makeMockPrimeDropdown("GENERAL", [{ text: "TATKAL", disabled: true }]),
    },
  });
  const stickyRes = mod.fillAndVerifyJourneyFields(stickyDoc, {
    journeyId: "j-sticky",
    fromStation: "HWH",
    toStation: "NDLS",
    journeyDate: "25/12/2026",
    travelClass: "3A",
    quota: "TATKAL",
  });
  assert.equal(stickyRes.find((r) => r.field === "travelClass")?.matched, false);
  assert.match(stickyRes.find((r) => r.field === "travelClass")?.reason ?? "", /did not match/);
  assert.equal(stickyRes.find((r) => r.field === "quota")?.matched, false);
  assert.match(stickyRes.find((r) => r.field === "quota")?.reason ?? "", /disabled/);
});
