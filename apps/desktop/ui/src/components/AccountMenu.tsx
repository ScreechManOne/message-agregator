import { createSignal, onCleanup, onMount, Show } from "solid-js";
import { ChartColumn, Moon, Plus, Settings, Sun, Waypoints } from "lucide-solid";
import { t } from "../i18n";
import { useStore } from "../store";

/** The only entry to sections that used to live in the left rail. Everything is also in the Ctrl K palette. */
export function AccountMenu() {
  const s = useStore();
  const [open, setOpen] = createSignal(false);
  let root: HTMLDivElement | undefined;
  const dark = () =>
    s.theme() === "dark" || (s.theme() === "system" && window.matchMedia("(prefers-color-scheme: dark)").matches);
  const go = (fn: () => void) => () => { setOpen(false); fn(); };
  const onDoc = (e: MouseEvent) => { if (root && !root.contains(e.target as Node)) setOpen(false); };
  const onKey = (e: KeyboardEvent) => { if (e.key === "Escape") setOpen(false); };
  onMount(() => { document.addEventListener("mousedown", onDoc); document.addEventListener("keydown", onKey); });
  onCleanup(() => { document.removeEventListener("mousedown", onDoc); document.removeEventListener("keydown", onKey); });
  return (
    <div class="account-menu" ref={root}>
      <button type="button" class="brand-btn" aria-label={t("nav.menu")} title={t("nav.menu")} aria-haspopup="menu" aria-expanded={open()}
        onClick={() => setOpen(!open())}>
        <Waypoints size={20} />
      </button>
      <Show when={open()}>
        <ul class="menu" role="menu">
          <li><button type="button" role="menuitem" class="menu-item" onClick={go(() => s.setSpace("analytics"))}>
            <ChartColumn size={18} /><span class="grow">{t("nav.analytics")}</span></button></li>
          <li><button type="button" role="menuitem" class="menu-item" onClick={go(() => s.setSpace("settings"))}>
            <Settings size={18} /><span class="grow">{t("nav.settings")}</span></button></li>
          <li><button type="button" role="menuitem" class="menu-item" onClick={() => s.setTheme(dark() ? "light" : "dark")}>
            <Show when={dark()} fallback={<Moon size={18} />}><Sun size={18} /></Show>
            <span class="grow">{dark() ? t("settings.theme.light") : t("settings.theme.dark")}</span></button></li>
          <li><button type="button" role="menuitem" class="menu-item" onClick={go(() => s.setWizardOpen(true))}>
            <Plus size={18} /><span class="grow">{t("nav.addAccount")}</span></button></li>
        </ul>
      </Show>
    </div>
  );
}
