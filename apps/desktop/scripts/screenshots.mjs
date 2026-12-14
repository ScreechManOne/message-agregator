// Takes screenshots of the key screens (mock data, no Tauri) in light and dark themes.
// Usage: node scripts/screenshots.mjs <base-url> <output-dir>
import { mkdirSync } from "node:fs";
import { chromium } from "playwright";

const base = process.argv[2] ?? "http://localhost:4173/";
const out = process.argv[3] ?? "screenshots";
mkdirSync(out, { recursive: true });

const open = (title) => async (p) => {
  await p.getByText(title, { exact: true }).first().click();
  await p.waitForTimeout(400);
};
// Media files are recorded and decoded in the page, so give them time before the first frame.
const openMedia = async (p) => {
  await open("Даша")(p);
  await p.waitForTimeout(2200);
};
const viaMenu = (name) => async (p) => {
  await p.getByLabel("Меню").click();
  await p.getByRole("menuitem", { name }).click();
};
const screens = [
  { name: "01-chat", run: open("Анна Смирнова") },
  {
    name: "02-email",
    run: async (p) => {
      await open("Договор и акт за ноябрь")(p);
      await p.getByText("Показать как письмо").click();
    },
  },
  {
    name: "03-channel-switch",
    run: async (p) => {
      await open("Договор и акт за ноябрь")(p);
      await p.getByLabel(/Канал отправки/).click();
    },
  },
  { name: "04-wizard-services", run: (p) => p.getByLabel("Добавить аккаунт").click() },
  {
    name: "05-wizard-qr",
    run: async (p) => {
      await p.getByLabel("Добавить аккаунт").click();
      await p.locator('button.service-card[data-service="whatsapp"]').click();
      await p.waitForTimeout(500);
    },
  },
  {
    name: "06-requests",
    run: async (p) => {
      await p.getByRole("tab", { name: "Запросы" }).click();
      await open("Неизвестный")(p);
    },
  },
  { name: "07-analytics", run: viaMenu("Аналитика") },
  { name: "08-settings", run: viaMenu("Настройки") },
  {
    name: "09-palette",
    run: async (p) => {
      await p.keyboard.press("Control+k");
      await p.keyboard.type("договор");
      await p.waitForTimeout(400);
    },
  },
  { name: "10-min-size", size: { width: 960, height: 600 }, run: open("Анна Смирнова") },
  {
    name: "15-themes-browser",
    run: async (p) => {
      await viaMenu("Настройки")(p);
      await p.getByText("Найти темы").click();
      await p.getByText("Лес", { exact: true }).waitFor();
      await p.getByText("Установить").first().click();
      await p.getByText("Установлена").waitFor();
      await p.getByText("Темы сообщества", { exact: true }).scrollIntoViewIfNeeded();
    },
  },
  {
    name: "16-theme-applied",
    run: async (p) => {
      await viaMenu("Настройки")(p);
      await p.getByText("Найти темы").click();
      await p.getByText("Лес", { exact: true }).waitFor();
      await p.getByText("Установить").first().click();
      await p.getByText("Установлена").waitFor();
      await p.getByText("Применить").last().click();
      await p.waitForTimeout(300);
      await p.getByRole("button", { name: "К чатам" }).click();
      await p.getByText("Анна Смирнова", { exact: true }).first().click();
    },
  },
  { name: "11-onboarding", onboarded: false },
  { name: "12-window-quick", hash: "#/quick", size: { width: 380, height: 460 } },
  {
    name: "13-window-quick-chat",
    hash: "#/quick",
    size: { width: 380, height: 460 },
    run: (p) => p.getByText("Мама", { exact: true }).first().click(),
  },
  { name: "14-window-chat", hash: "#/chat/c-anna-tg", size: { width: 520, height: 720 } },
  { name: "15-media-chat", run: openMedia },
  {
    name: "16-media-viewer-image",
    run: async (p) => {
      await openMedia(p);
      await p.getByLabel("Открыть lake.jpg").first().click();
      await p.waitForTimeout(500);
    },
  },
  {
    name: "17-media-viewer-video",
    run: async (p) => {
      await openMedia(p);
      await p.getByLabel("Открыть trip.mp4").first().click();
      await p.keyboard.press("Space");
      await p.waitForTimeout(800);
    },
  },
  {
    name: "18-media-round-sound",
    run: async (p) => {
      await openMedia(p);
      await p.getByLabel("Видеосообщение").first().click();
      await p.waitForTimeout(700);
    },
  },
  {
    name: "19-media-audio-bar",
    run: async (p) => {
      await openMedia(p);
      await p.getByLabel("Воспроизвести").first().click();
      await p.waitForTimeout(900);
    },
  },
];

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH || undefined });
for (const theme of ["light", "dark"]) {
  for (const s of screens) {
    const ctx = await browser.newContext({
      viewport: s.size ?? { width: 1440, height: 900 },
      colorScheme: theme,
    });
    const page = await ctx.newPage();
    page.on("pageerror", (e) => {
      throw e;
    });
    await page.addInitScript(
      ([onboarded]) => {
        try {
          localStorage.setItem("most.locale", "ru");
          if (onboarded) localStorage.setItem("most.onboarded", "1");
        } catch {
          // sandboxed frames have no storage
        }
      },
      [s.onboarded !== false],
    );
    await page.goto(base + (s.hash ?? ""));
    await page.waitForTimeout(600);
    await s.run?.(page);
    await page.waitForTimeout(300);
    await page.screenshot({ path: `${out}/${theme}-${s.name}.png` });
    await ctx.close();
  }
}
await browser.close();
