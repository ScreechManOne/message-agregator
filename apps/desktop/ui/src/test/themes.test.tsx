import { fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { beforeEach, describe, expect, it } from "vitest";
import App from "../App";
import { createMockCore } from "../core/mock";
import { THEME_STYLE_ID, applyThemeCss, resolveMode } from "../themeApply";

const styleEl = () => document.getElementById(THEME_STYLE_ID);

describe("applyThemeCss", () => {
  it("keeps exactly one style element and removes it for the built-in theme", () => {
    applyThemeCss(":root{--radius:3px}");
    applyThemeCss(":root{--radius:5px}");
    expect(document.querySelectorAll(`#${THEME_STYLE_ID}`).length).toBe(1);
    expect(styleEl()?.textContent).toBe(":root{--radius:5px}");
    applyThemeCss(null);
    expect(styleEl()).toBeNull();
  });

  it("resolves explicit modes without asking the system", () => {
    expect(resolveMode("dark")).toBe("dark");
    expect(resolveMode("light")).toBe("light");
  });
});

describe("theme browser in settings", () => {
  beforeEach(() => {
    localStorage.clear();
    localStorage.setItem("most.onboarded", "1");
    applyThemeCss(null);
  });

  it("installs a community theme, applies it and goes back to the built-in one", async () => {
    render(() => <App core={createMockCore()} />);
    fireEvent.click(await screen.findByLabelText("Меню"));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Настройки" }));
    fireEvent.click(await screen.findByText("Найти темы"));
    await screen.findByText("Лес");
    expect(screen.getByText("Бумага")).toBeTruthy();

    fireEvent.click(screen.getAllByText("Установить")[0]!);
    await waitFor(() => expect(screen.getByText("Установлена")).toBeTruthy());

    const applyButtons = await screen.findAllByText("Применить");
    fireEvent.click(applyButtons[applyButtons.length - 1]!);
    await waitFor(() => expect(styleEl()?.textContent).toContain("--radius: 14px"));
    expect(localStorage.getItem("most.communityTheme")).toBe("forest");
    expect(document.documentElement.getAttribute("data-mode")).toMatch(/^(light|dark)$/);

    fireEvent.click(screen.getAllByText("Применить")[0]!);
    await waitFor(() => expect(styleEl()).toBeNull());
    expect(localStorage.getItem("most.communityTheme")).toBe("");
  });

  it("falls back to the built-in theme when a theme cannot be loaded", async () => {
    const core = createMockCore();
    render(() => <App core={core} />);
    fireEvent.click(await screen.findByLabelText("Меню"));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Настройки" }));
    fireEvent.click(await screen.findByText("Найти темы"));
    await screen.findByText("Лес");
    fireEvent.click(screen.getAllByText("Установить")[0]!);
    const buttons = await screen.findAllByText("Применить");
    core.themes.css = async () => {
      throw { code: "invalid_input", message: "css: @import is not allowed" };
    };
    fireEvent.click(buttons[buttons.length - 1]!);
    await screen.findByText(/Не удалось применить тему/);
    expect(styleEl()).toBeNull();
    expect(localStorage.getItem("most.communityTheme")).toBe("");
  });
});
