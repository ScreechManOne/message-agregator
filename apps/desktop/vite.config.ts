import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
import solid from "vite-plugin-solid";

const designDir = fileURLToPath(new URL("../../design", import.meta.url));

// Settings follow the Tauri 2 + Vite guide: fixed port, no screen clearing.
export default defineConfig({
  root: "ui",
  plugins: [solid()],
  clearScreen: false,
  resolve: {
    alias: { "@design": designDir },
  },
  server: {
    port: 1420,
    strictPort: true,
    fs: { allow: [".", designDir] },
  },
  envPrefix: ["VITE_", "TAURI_ENV_"],
  build: {
    outDir: "../dist",
    emptyOutDir: true,
    target: "es2022",
  },
});
