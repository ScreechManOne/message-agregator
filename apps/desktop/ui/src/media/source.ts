// Turns media handles into URLs the webview can show or play. The core does the work
// (download, decryption, thumbnails, disk cache) and returns a file path; this only maps it.
import { convertFileSrc } from "@tauri-apps/api/core";
import type { Attachment, MediaId, MediaVariant } from "../bindings/types";
import type { CoreClient } from "../core/client";

const cache = new Map<string, Promise<string>>();

/** Paths from the Tauri core go through the asset protocol; the browser mock returns ready URLs. */
export function toSrc(path: string): string {
  return /^(data:|blob:|https?:)/.test(path) ? path : convertFileSrc(path);
}

export const thumb = (width: number, height: number): MediaVariant => ({ type: "thumbnail", width, height });
export const original: MediaVariant = { type: "original" };

/** Resolves once per (media, variant); repeated calls share the same promise. */
export function mediaSrc(core: CoreClient, id: MediaId, variant: MediaVariant, mime: string): Promise<string> {
  const key = `${id}|${JSON.stringify(variant)}`;
  let hit = cache.get(key);
  if (!hit) {
    hit = core.getMedia(id, variant, mime).then((f) => toSrc(f.path));
    // A failure must not stay cached, or the next try would fail without asking the core.
    hit.catch(() => cache.delete(key));
    cache.set(key, hit);
  }
  return hit;
}

export const attachmentSrc = (core: CoreClient, a: Attachment, variant: MediaVariant) =>
  mediaSrc(core, a.id, variant, a.mime);

/** Name without extension, for the title of a track. */
export function trackTitle(name: string): string {
  return name.replace(/\.[^./\\]+$/, "").replace(/[_]+/g, " ").trim() || name;
}

/** Exposed for tests. */
export const _clearMediaCache = () => cache.clear();
