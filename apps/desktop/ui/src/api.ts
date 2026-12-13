// Thin wrappers over Tauri commands. All logic lives in Rust (most-core).
import { invoke, isTauri } from "@tauri-apps/api/core";

export interface AppInfo {
  name: string;
  version: string;
}

export async function appInfo(): Promise<AppInfo | undefined> {
  // In a plain browser (`npm run dev` without Tauri) there is no backend.
  if (!isTauri()) return undefined;
  return invoke<AppInfo>("app_info");
}
