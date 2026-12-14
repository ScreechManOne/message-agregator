import { createSignal, onCleanup } from "solid-js";

/** The window the interface was opened as. The Tauri shell picks it by the URL hash. */
export type Route =
  | { kind: "main" }
  | { kind: "quick" }
  | { kind: "chat"; conversation: string };

export function parseRoute(hash: string): Route {
  const path = hash.replace(/^#/, "");
  if (path === "/quick") return { kind: "quick" };
  const m = /^\/chat\/(.+)$/.exec(path);
  if (m) {
    try {
      return { kind: "chat", conversation: decodeURIComponent(m[1]!) };
    } catch {
      return { kind: "main" };
    }
  }
  return { kind: "main" };
}

export function createRoute(): () => Route {
  const [route, setRoute] = createSignal(parseRoute(window.location.hash));
  const onHash = () => setRoute(parseRoute(window.location.hash));
  window.addEventListener("hashchange", onHash);
  onCleanup(() => window.removeEventListener("hashchange", onHash));
  return route;
}
