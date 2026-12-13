import type { CoreClient } from "./client";
import { createMockCore } from "./mock";
import { createTauriCore } from "./tauri";

/**
 * The mock is the default so the interface works before the backend lands.
 * Set `VITE_USE_CORE=1` (inside Tauri) to talk to the real core.
 */
export function createCore(): CoreClient {
  if (import.meta.env.VITE_USE_CORE === "1") return createTauriCore();
  return createMockCore();
}
