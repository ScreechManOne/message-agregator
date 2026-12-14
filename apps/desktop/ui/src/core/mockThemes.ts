// Mock community themes for the browser build and the screenshots.
// These are sample themes by outside authors, so they use their own colors on purpose.
import type { CatalogItem, InstalledTheme } from "../bindings/commands";
import type { ThemeClient } from "./client";

const preview = (bg: string, panel: string, accent: string, text: string) =>
  "data:image/svg+xml," +
  encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 200"><rect width="320" height="200" fill="${bg}"/>` +
      `<rect width="64" height="200" fill="${panel}"/><rect x="80" y="20" width="110" height="26" rx="6" fill="${panel}"/>` +
      `<rect x="150" y="60" width="120" height="26" rx="6" fill="${accent}"/><rect x="80" y="100" width="150" height="26" rx="6" fill="${panel}"/>` +
      `<rect x="80" y="160" width="220" height="24" rx="6" fill="${panel}"/><rect x="92" y="170" width="70" height="4" fill="${text}"/></svg>`,
  );

const manifest = (name: string, author: string, version: string, description: string, modes: ("light" | "dark")[]) => ({
  name, author, version, description, modes, minAppVersion: "0.1.0",
});

const THEMES: { item: CatalogItem; css: string }[] = [
  {
    item: {
      id: "forest", repo: "ivan/most-theme-forest", error: null,
      manifest: manifest("Лес", "Иван", "1.2.0", "Спокойные зелёные тона и мягкие углы.", ["light", "dark"]),
      screenshot: preview("rgb(222 232 224)", "rgb(190 208 194)", "rgb(46 125 90)", "rgb(30 52 40)"),
    },
    css: `:root { --radius: 14px; --accent: rgb(46 125 90); --bubble-own: rgb(46 125 90); --on-accent: rgb(240 248 242); --accent-text: rgb(30 90 62); --bg-app: rgb(222 232 224); --bg-panel: rgb(190 208 194); --bg-raised: rgb(222 232 224); --bg-selected: rgb(46 125 90 / 25%); --bubble-other: rgb(190 208 194); }
:root[data-mode="dark"] { --bg-app: rgb(24 38 31); --bg-panel: rgb(34 54 44); --bg-raised: rgb(40 62 50); --bubble-other: rgb(40 62 50); --accent: rgb(96 190 140); --bubble-own: rgb(60 140 100); --on-accent: rgb(240 248 242); --accent-text: rgb(130 215 170); --text-primary: rgb(226 238 230); --text-secondary: rgb(176 200 186); }`,
  },
  {
    item: {
      id: "paper", repo: "anna/most-paper", error: null,
      manifest: manifest("Бумага", "Анна", "0.4.1", "Тёплая светлая тема с чёткими углами.", ["light"]),
      screenshot: preview("rgb(250 246 238)", "rgb(238 230 214)", "rgb(176 96 48)", "rgb(60 44 30)"),
    },
    css: `:root { --radius: 3px; --accent: rgb(176 96 48); --bubble-own: rgb(176 96 48); --on-accent: rgb(255 250 244); --accent-text: rgb(130 66 26); --bg-app: rgb(250 246 238); --bg-panel: rgb(238 230 214); --bg-raised: rgb(250 246 238); --bubble-other: rgb(238 230 214); --text-primary: rgb(60 44 30); }`,
  },
  {
    item: {
      id: "midnight", repo: "dev/most-midnight", error: null,
      manifest: manifest("Полночь", "dev", "2.0.0", "Глубокий синий для вечерней работы.", ["dark"]),
      screenshot: preview("rgb(14 20 38)", "rgb(26 36 62)", "rgb(110 150 255)", "rgb(220 228 250)"),
    },
    css: `:root[data-mode="dark"] { --bg-app: rgb(14 20 38); --bg-panel: rgb(26 36 62); --bg-raised: rgb(32 44 74); --bubble-other: rgb(32 44 74); --accent: rgb(110 150 255); --bubble-own: rgb(70 104 200); --on-accent: rgb(240 244 255); --accent-text: rgb(150 180 255); --text-primary: rgb(220 228 250); --text-secondary: rgb(170 184 220); }`,
  },
];

/** In-memory theme store with the same behavior as the Rust one (no network). */
export function createMockThemes(): ThemeClient {
  const installed = new Map<string, InstalledTheme>();
  const css = new Map<string, string>();
  const find = (id: string) => THEMES.find((t) => t.item.id === id);
  return {
    async listInstalled() {
      return [...installed.values()].sort((a, b) => a.id.localeCompare(b.id));
    },
    async browse() {
      return THEMES.map((t) => t.item);
    },
    async install(id) {
      const t = find(id);
      if (!t?.item.manifest) throw { code: "not_found", message: `theme ${id} is not in the list` };
      const theme: InstalledTheme = { id, manifest: t.item.manifest, source: { repo: t.item.repo, ref: null, local_path: null } };
      installed.set(id, theme);
      css.set(id, t.css);
      return theme;
    },
    async uninstall(id) {
      installed.delete(id);
      css.delete(id);
    },
    async css(id) {
      const c = css.get(id);
      if (c === undefined) throw { code: "not_found", message: `theme ${id} is not installed` };
      return c;
    },
    async linkLocal(path) {
      throw { code: "unsupported", message: `Подключение папки (${path}) работает только в приложении для компьютера` };
    },
  };
}
