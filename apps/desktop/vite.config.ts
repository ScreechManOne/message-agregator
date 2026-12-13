import { fileURLToPath } from "node:url";
import { defineConfig } from "vitest/config";
import solid from "vite-plugin-solid";

const designDir = fileURLToPath(new URL("../../design", import.meta.url));

// Settings follow the Tauri 2 + Vite guide: fixed port, no screen clearing.
export default defineConfig({
  root: "ui",
  plugins: [solid()],
  clearScreen: false,
  resolve: {
    alias: { "@design": designDir },
    conditions: ["development", "browser"],
  },
  server: {
    port: 1420,
    strictPort: true,
    fs: { allow: [".", designDir] },
  },
  test: {
    environment: "jsdom",
    setupFiles: ["src/test/setup.ts"],
    include: ["src/**/*.test.{ts,tsx}"],
    server: { deps: { inline: [/solid-js/, /@solidjs/, /lucide-solid/] } },
  },
  envPrefix: ["VITE_", "TAURI_ENV_"],
  build: {
    outDir: "../dist",
    emptyOutDir: true,
    target: "es2022",
  },
});
