// Writes update.json for a new release, which installed apps read to offer it.
//
//   node scripts/make-update-manifest.mjs --url <https link of the setup.exe> [--file <setup.exe>] [--required] [--min 0.2.0] [--notes notes.json]
//
// The hash must be that of the very file users download: an installer built
// by the Release workflow differs from one built here, so download the
// published asset and pass it with --file. Without --file the local build in
// src-tauri/target is used. The version comes from tauri.conf.json. --notes points to a JSON file
// such as { "vi": ["..."], "en": ["..."] }; without it the notes of the
// current update.json are kept. Publish the installer at --url first, then
// commit update.json: apps check it on start, when the network returns and
// every 6 hours.
//
// The Release workflow publishes a draft: publish it before committing
// update.json, or the link answers 404.
//
// --required makes every older version update before it can be used again.
// --min X makes only versions older than X update (the rest may wait).
import { createHash } from "node:crypto";
import { readFileSync, statSync, writeFileSync, existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const opt = (name) => {
  const i = args.indexOf(name);
  return i >= 0 ? args[i + 1] : undefined;
};

const conf = JSON.parse(readFileSync(join(root, "src-tauri", "tauri.conf.json"), "utf8"));
const version = conf.version;
const productName = conf.productName ?? "AnnnTube";
const installer =
  opt("--file") ??
  join(root, "src-tauri", "target", "release", "bundle", "nsis", `${productName}_${version}_x64-setup.exe`);
if (!existsSync(installer)) {
  console.error(`Installer not found: ${installer}\nPass the published file with --file, or build it with: npx tauri build`);
  process.exit(1);
}
if (!installer.includes(version)) {
  console.warn(`Warning: ${installer} does not carry version ${version} in its name.`);
}
const url = opt("--url");
if (!url || !url.startsWith("https://")) {
  console.error("Give the https link where the installer is published: --url https://...");
  process.exit(1);
}

const manifestPath = join(root, "update.json");
const previous = existsSync(manifestPath) ? JSON.parse(readFileSync(manifestPath, "utf8")) : {};
const notesFile = opt("--notes");
const notes = notesFile ? JSON.parse(readFileSync(notesFile, "utf8")) : (previous.notes ?? {});

const manifest = {
  version,
  // Local calendar date (sv-SE formats as YYYY-MM-DD); UTC can be a day off.
  date: new Date().toLocaleDateString("sv-SE"),
  required: args.includes("--required"),
  min_version: opt("--min") ?? previous.min_version ?? "0.0.0",
  notes,
  platforms: {
    ...(previous.platforms ?? {}),
    "windows-x86_64": {
      url,
      sha256: createHash("sha256").update(readFileSync(installer)).digest("hex"),
      size: statSync(installer).size,
    },
  },
};
writeFileSync(manifestPath, JSON.stringify(manifest, null, 2) + "\n");
console.log(`update.json -> ${version} (${manifest.required ? "required" : "optional"}, min ${manifest.min_version})`);
