import test from "node:test";
import assert from "node:assert/strict";
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const { chromium } = require(path.resolve(root, "../node_modules/playwright-core"));
const esbuild = require(path.resolve(root, "../node_modules/esbuild/lib/main.js"));

function findChromeExecutable() {
  const candidates = [
    process.env.CHROME_PATH,
    "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
    "C:\\Program Files (x86)\\Google\\Chrome\\Application\\chrome.exe",
    process.env.LocalAppData
      ? path.join(process.env.LocalAppData, "Google", "Chrome", "Application", "chrome.exe")
      : null,
  ].filter(Boolean);
  return candidates.find((p) => fs.existsSync(p)) ?? null;
}

function buildMockIrctcHtml() {
  return `<!doctype html>
<html>
<head><meta charset="utf-8"><title>Mock IRCTC NGeT</title></head>
<body>
  <div id="app">
    <p-autocomplete formcontrolname="origin"><input id="from-input" aria-label="From" /></p-autocomplete>
    <p-autocomplete formcontrolname="destination"><input id="to-input" aria-label="To" /></p-autocomplete>
    <p-calendar formcontrolname="journeyDate"><input id="date-input" placeholder="DD/MM/YYYY" /></p-calendar>

    <p-dropdown id="dd-class" formcontrolname="journeyClass">
      <div class="p-dropdown">
        <span class="p-dropdown-label">All Classes</span>
        <button type="button" class="p-dropdown-trigger">▼</button>
      </div>
    </p-dropdown>

    <p-dropdown id="dd-quota" formcontrolname="journeyQuota">
      <div class="p-dropdown">
        <span class="p-dropdown-label">GENERAL</span>
        <button type="button" class="p-dropdown-trigger">▼</button>
      </div>
    </p-dropdown>

    <input id="unrelated-notes" value="do-not-touch" />

    <div id="passengers">
      ${[1, 2, 3, 4]
        .map(
          (i) => `
        <app-passenger class="passenger-row" data-row="${i}">
          <input formcontrolname="passengerName" placeholder="Passenger Name" />
          <input formcontrolname="passengerAge" placeholder="Age" />
          <select formcontrolname="passengerGender">
            <option value="">Select</option>
            <option value="Male">Male</option>
            <option value="Female">Female</option>
            <option value="Transgender">Transgender</option>
          </select>
          <select formcontrolname="passengerBerthChoice">
            <option value="No preference">No preference</option>
            <option value="Lower">Lower</option>
            <option value="Middle">Middle</option>
            <option value="Upper">Upper</option>
            <option value="Side Lower">Side Lower</option>
            <option value="Side Upper">Side Upper</option>
          </select>
        </app-passenger>`
        )
        .join("")}
    </div>
  </div>

  <script>
    window.__mockConfig = {
      tatkalAvailable: true,
      tatkalDisabled: false,
      stickyClassLabel: false,
      delayMs: 25
    };

    const CLASS_OPTIONS = [
      "AC First Class (1A)",
      "AC 2 Tier (2A)",
      "AC 3 Tier (3A)",
      "AC 3 Economy (3E)",
      "AC Chair car (CC)",
      "Sleeper (SL)",
      "First Class (FC)",
      "Second Sitting (2S)"
    ];

    function mountPrimeDropdown(ddId, getOptions, isDisabledFn, isStickyFn) {
      const dd = document.getElementById(ddId);
      const trigger = dd.querySelector(".p-dropdown-trigger");
      const label = dd.querySelector(".p-dropdown-label");
      let panel = null;

      trigger.addEventListener("click", () => {
        if (panel) {
          panel.remove();
          panel = null;
          return;
        }
        setTimeout(() => {
          const p = document.createElement("div");
          p.className = "p-dropdown-panel";
          p.setAttribute("role", "listbox");
          for (const text of getOptions()) {
            const li = document.createElement("li");
            li.setAttribute("role", "option");
            const disabled = isDisabledFn(text);
            li.className = disabled ? "p-dropdown-item p-disabled" : "p-dropdown-item";
            if (disabled) li.setAttribute("aria-disabled", "true");
            li.textContent = text;
            li.addEventListener("click", () => {
              if (disabled) return;
              if (!isStickyFn()) label.textContent = text;
              p.remove();
              panel = null;
            });
            p.appendChild(li);
          }
          document.body.appendChild(p);
          panel = p;
        }, window.__mockConfig.delayMs);
      });
    }

    mountPrimeDropdown(
      "dd-class",
      () => CLASS_OPTIONS,
      () => false,
      () => window.__mockConfig.stickyClassLabel
    );

    mountPrimeDropdown(
      "dd-quota",
      () => window.__mockConfig.tatkalAvailable
        ? ["GENERAL", "LADIES", "PREMIUM TATKAL", "TATKAL"]
        : ["GENERAL", "LADIES"],
      (t) => t === "TATKAL" && window.__mockConfig.tatkalDisabled,
      () => false
    );
  </script>
</body>
</html>`;
}

test("Playwright real-Chrome integration: delayed PrimeNG dropdowns, all 8 classes, Tatkal quota, and 1-4 passengers", async (t) => {
  const chromePath = findChromeExecutable();
  if (!chromePath) {
    t.skip("Google Chrome binary not found on runner.");
    return;
  }

  const built = await esbuild.build({
    stdin: {
      contents: `
        import { fillAndVerifyJourneyFieldsAsync } from "./content/journey-assistant.ts";
        import { fillAndVerifyPassengerFields } from "./content/passenger-assistant.ts";
        import { detectVisibleConfirmation } from "./content/confirmation-detector.ts";
        window.__tatkalxTest = {
          fillAndVerifyJourneyFieldsAsync,
          fillAndVerifyPassengerFields,
          detectVisibleConfirmation,
        };
      `,
      resolveDir: root,
      loader: "ts",
    },
    bundle: true,
    write: false,
    format: "iife",
  });
  const helperScript = built.outputFiles[0].text;

  const html = buildMockIrctcHtml();
  const server = http.createServer((_req, res) => {
    res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
    res.end(html);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const addr = server.address();
  const baseUrl = `http://127.0.0.1:${addr.port}/nget/train-search`;

  const browser = await chromium.launch({
    executablePath: chromePath,
    headless: true,
    args: ["--no-sandbox"],
  });

  try {
    const page = await browser.newPage();
    await page.goto(baseUrl);
    await page.addScriptTag({ content: helperScript });

    // 1. Test all 8 classes + TATKAL quota with delayed PrimeNG overlay rendering (25ms)
    for (const cls of ["1A", "2A", "3A", "3E", "CC", "SL", "FC", "2S"]) {
      const results = await page.evaluate(async (travelClass) => {
        return await window.__tatkalxTest.fillAndVerifyJourneyFieldsAsync(document, {
          journeyId: "j-pw",
          fromStation: "HWH",
          toStation: "NDLS",
          journeyDate: "25/12/2026",
          travelClass,
          quota: "TATKAL",
        });
      }, cls);

      assert.equal(results.find((r) => r.field === "fromStation")?.matched, true);
      assert.equal(results.find((r) => r.field === "toStation")?.matched, true);
      assert.equal(results.find((r) => r.field === "journeyDate")?.matched, true);
      assert.equal(results.find((r) => r.field === "travelClass")?.matched, true, `Class ${cls}: ${JSON.stringify(results)}`);
      assert.equal(results.find((r) => r.field === "quota")?.matched, true, `Quota for ${cls}`);
    }

    // 2. Test unavailable TATKAL option does NOT silently select GENERAL
    await page.evaluate(() => {
      document.querySelector("#dd-quota .p-dropdown-label").textContent = "GENERAL";
      window.__mockConfig.tatkalAvailable = false;
    });
    const missingQuota = await page.evaluate(async () => {
      return await window.__tatkalxTest.fillAndVerifyJourneyFieldsAsync(document, {
        journeyId: "j-pw",
        fromStation: "HWH",
        toStation: "NDLS",
        journeyDate: "25/12/2026",
        travelClass: "3A",
        quota: "TATKAL",
      });
    });
    assert.equal(missingQuota.find((r) => r.field === "quota")?.matched, false);
    const quotaLabelAfter = await page.textContent("#dd-quota .p-dropdown-label");
    assert.equal(quotaLabelAfter, "GENERAL");

    // 3. Test sticky class label failure detection
    await page.evaluate(() => {
      document.querySelector("#dd-class .p-dropdown-label").textContent = "All Classes";
      window.__mockConfig.tatkalAvailable = true;
      window.__mockConfig.stickyClassLabel = true;
    });
    const stickyRes = await page.evaluate(async () => {
      return await window.__tatkalxTest.fillAndVerifyJourneyFieldsAsync(document, {
        journeyId: "j-pw",
        fromStation: "HWH",
        toStation: "NDLS",
        journeyDate: "25/12/2026",
        travelClass: "3A",
        quota: "TATKAL",
      });
    });
    assert.equal(stickyRes.find((r) => r.field === "travelClass")?.matched, false);

    // 4. Test 4 passengers fill + verification + unrelated field untouched
    const paxRes = await page.evaluate(() => {
      return window.__tatkalxTest.fillAndVerifyPassengerFields(document, {
        journeyId: "j-pw",
        passengers: [
          { name: "Aarav Verma", age: 28, gender: "Male", berth: "Lower" },
          { name: "Riya Sen", age: 26, gender: "Female", berth: "Side Lower" },
          { name: "Kabir Das", age: 40, gender: "Male", berth: "Upper" },
          { name: "Meera Nair", age: 34, gender: "Female", berth: "Middle" },
        ],
      });
    });
    assert.equal(paxRes.length, 16);
    assert.equal(paxRes.every((r) => r.matched), true);
    assert.equal(await page.inputValue("#unrelated-notes"), "do-not-touch");
  } finally {
    await browser.close();
    server.close();
  }
});
