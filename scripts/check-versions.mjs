// Checks that every file naming the app's version names the same one.
//
//   node scripts/check-versions.mjs            # the files agree
//   node scripts/check-versions.mjs v0.2.1     # ...and match this release tag
import { readFileSync } from "node:fs";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const cargoVersion = (text) => /name = "annntube"\r?\nversion = "([^"]+)"/.exec(text)?.[1];

const versions = {
  "package.json": JSON.parse(read("package.json")).version,
  "package-lock.json": JSON.parse(read("package-lock.json")).packages[""].version,
  "src-tauri/tauri.conf.json": JSON.parse(read("src-tauri/tauri.conf.json")).version,
  "src-tauri/Cargo.toml": cargoVersion(read("src-tauri/Cargo.toml")),
  "src-tauri/Cargo.lock": cargoVersion(read("src-tauri/Cargo.lock")),
};
const tag = process.argv[2];
if (tag) versions[`tag ${tag}`] = tag.replace(/^v/, "");

if (new Set(Object.values(versions)).size !== 1) {
  console.error("The versions differ:");
  for (const [where, version] of Object.entries(versions)) console.error(`  ${where}: ${version}`);
  process.exit(1);
}
console.log(`Version ${versions["package.json"]} everywhere`);
