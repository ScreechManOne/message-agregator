import type { CoreClient } from "./client";
import { createMockCore } from "./mock";
import { createTauriCore } from "./tauri";

/**
 * Inside the Tauri shell the interface talks to the real core. In a browser (development,
 * screenshots, tests) it falls back to the mock. `VITE_USE_CORE=0` forces the mock even
 * inside Tauri, `VITE_USE_CORE=1` forces the real core.
 */
export function createCore(): CoreClient {
  const forced = import.meta.env.VITE_USE_CORE;
  if (forced === "0") return createMockCore();
  if (forced === "1" || "__TAURI_INTERNALS__" in window) return createTauriCore();
  return createMockCore();
}
