import { fileURLToPath } from "node:url";
import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";

// @ts-expect-error process is a nodejs global
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(async () => ({
  plugins: [react()],
  // Named, so tests keep their cache there too instead of in src.
  cacheDir: fileURLToPath(new URL("./node_modules/.vite", import.meta.url)),
  clearScreen: false,
  // Several waits of a UI test, each up to 5 s on a busy computer.
  test: { testTimeout: 20_000 },
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? { protocol: "ws", host, port: 1421 }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
}));
