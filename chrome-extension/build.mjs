import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const esbuild = require(path.resolve("../node_modules/esbuild/lib/main.js"));

const root = path.dirname(fileURLToPath(import.meta.url));
const outDir = path.join(root, "dist");

fs.rmSync(outDir, { recursive: true, force: true });
fs.mkdirSync(path.join(outDir, "background"), { recursive: true });
fs.mkdirSync(path.join(outDir, "content"), { recursive: true });
fs.mkdirSync(path.join(outDir, "popup"), { recursive: true });

await esbuild.build({
  entryPoints: [path.join(root, "background", "service-worker.ts")],
  bundle: true,
  format: "esm",
  target: "chrome120",
  outfile: path.join(outDir, "background", "service-worker.js"),
});

await esbuild.build({
  entryPoints: [path.join(root, "content", "irctc-detector.ts")],
  bundle: true,
  format: "iife",
  target: "chrome120",
  outfile: path.join(outDir, "content", "irctc-detector.js"),
});

await esbuild.build({
  entryPoints: [path.join(root, "popup", "popup.ts")],
  bundle: true,
  format: "esm",
  target: "chrome120",
  outfile: path.join(outDir, "popup", "popup.js"),
});

fs.copyFileSync(path.join(root, "manifest.json"), path.join(outDir, "manifest.json"));
fs.copyFileSync(path.join(root, "popup", "popup.html"), path.join(outDir, "popup", "popup.html"));
fs.copyFileSync(path.join(root, "popup", "popup.css"), path.join(outDir, "popup", "popup.css"));

console.log("Built TatkalX Chrome Companion into chrome-extension/dist");
