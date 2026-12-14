// Applies a community theme: its CSS goes into one <style> element at the end of <head>.
// The CSS was already checked by the Rust side (`most-themes`, css::check); the CSP of the
// shell (`default-src 'self'`) is a second line of defense against remote loads.
//
// Theme CSS is not layered, while the built-in tokens live in `@layer tokens`
// (design/tokens.css), so a theme always wins over the defaults whatever its selectors.

import type { ThemeChoice } from "./store";

export const THEME_STYLE_ID = "community-theme";

/** Puts the CSS into the page, or removes the theme when `css` is null. */
export function applyThemeCss(css: string | null): void {
  const existing = document.getElementById(THEME_STYLE_ID);
  if (css === null) {
    existing?.remove();
    return;
  }
  const el = existing ?? document.createElement("style");
  el.id = THEME_STYLE_ID;
  el.textContent = css;
  if (!existing) document.head.appendChild(el);
}

/** `light` or `dark` after resolving "system" with the OS setting. */
export function resolveMode(choice: ThemeChoice): "light" | "dark" {
  if (choice !== "system") return choice;
  return window.matchMedia?.("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}
