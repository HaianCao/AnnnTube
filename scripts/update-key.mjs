// The key that signs release announcements (update.json).
//
//   node scripts/update-key.mjs --generate [--key <file>]   make a new key pair
//   node scripts/update-key.mjs [--key <file>]              print the public key of a key
//
// The private key stays on the release maker's computer, by default in
// ~/.annntube/update-signing-key.pem, never in the repository: whoever has it
// can make installed apps run any installer. Keep a backup somewhere safe.
// Losing it means the next release cannot be signed, and installed apps
// refuse unsigned announcements: they would have to be updated by hand.
//
// The public key printed goes into UPDATE_PUBLIC_KEY in
// src-tauri/src/updater.rs; only apps built with it accept what this key
// signs. To change keys, ship one release signed by the old key with the new
// public key in it, then sign with the new key.
import { createPrivateKey, createPublicKey, generateKeyPairSync } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { pathToFileURL } from "node:url";

export const DEFAULT_KEY = join(homedir(), ".annntube", "update-signing-key.pem");

/** The raw 32-byte Ed25519 public key, as hex, of a private key. */
export function publicKeyHex(privateKey) {
  const der = createPublicKey(privateKey).export({ type: "spki", format: "der" });
  return der.subarray(der.length - 32).toString("hex");
}

export function loadKey(file = DEFAULT_KEY) {
  if (!existsSync(file)) {
    throw new Error(`No signing key at ${file}. Make one with: node scripts/update-key.mjs --generate`);
  }
  const key = createPrivateKey(readFileSync(file));
  if (key.asymmetricKeyType !== "ed25519") throw new Error(`${file} is not an Ed25519 key`);
  return key;
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const args = process.argv.slice(2);
  const i = args.indexOf("--key");
  const file = i >= 0 ? args[i + 1] : DEFAULT_KEY;
  if (args.includes("--generate")) {
    if (existsSync(file)) {
      console.error(`${file} exists already; refusing to replace a signing key.`);
      process.exit(1);
    }
    const { privateKey } = generateKeyPairSync("ed25519");
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, privateKey.export({ type: "pkcs8", format: "pem" }), { mode: 0o600 });
    console.log(`Private key: ${file} (back it up; never commit it)`);
  }
  console.log(`Public key: ${publicKeyHex(loadKey(file))}`);
}
