import { For, Show } from "solid-js";
import { Plus, Unplug } from "lucide-solid";
import { ServiceBadge } from "../components/ServiceBadge";
import { BackLink } from "../components/BackLink";
import { locale, setLocale, t, type Key } from "../i18n";
import { serviceKey } from "../services";
import { ThemeBrowser } from "./ThemeBrowser";
import { useStore, type ThemeChoice } from "../store";

const SHORTCUTS: [string, Key][] = [
  ["Ctrl K", "kbd.palette"], ["J", "kbd.next"], ["K", "kbd.prev"],
  ["E", "kbd.archive"], ["R", "kbd.reply"], ["S", "kbd.snooze"], ["P", "kbd.pin"],
];

export function Settings() {
  const s = useStore();
  async function disconnect(id: string) {
    await s.core.disconnectAccount(id);
    await s.refreshAccounts();
  }
  return (
    <section class="page">
      <BackLink />
      <h1>{t("settings.title")}</h1>
      <h3>{t("settings.appearance")}</h3>
      <div class="setting-row">
        <span>{t("settings.theme")}</span>
        <div class="segmented" role="radiogroup" aria-label={t("settings.theme")}>
          <For each={["system", "light", "dark"] as ThemeChoice[]}>
            {(v) => (
              <button type="button" role="radio" aria-checked={s.theme() === v} classList={{ active: s.theme() === v }} onClick={() => s.setTheme(v)}>
                {t(`settings.theme.${v}` as Key)}
              </button>
            )}
          </For>
        </div>
      </div>
      <div class="setting-row">
        <span>{t("settings.language")}</span>
        <div class="segmented" role="radiogroup" aria-label={t("settings.language")}>
          <For each={[["ru", "Русский"], ["en", "English"]] as const}>
            {([v, label]) => (
              <button type="button" role="radio" aria-checked={locale() === v} classList={{ active: locale() === v }} onClick={() => setLocale(v)}>
                {label}
              </button>
            )}
          </For>
        </div>
      </div>
      <ThemeBrowser />
      <h3>{t("settings.connections")}</h3>
      <ul class="connections">
        <For each={s.accounts()} fallback={<li class="muted">{t("settings.noAccounts")}</li>}>
          {(a) => (
            <li class="connection">
              <ServiceBadge service={a.service} size={24} />
              <div class="grow">
                <div>{t(serviceKey(a.service))} · {a.label}</div>
                <div class="muted small" data-state={a.state}>{t(`state.${a.state}` as Key)}</div>
              </div>
              <button type="button" class="btn" onClick={() => void disconnect(a.id)}>
                <Unplug size={14} /> {t("settings.disconnect")}
              </button>
            </li>
          )}
        </For>
      </ul>
      <button type="button" class="btn primary" onClick={() => s.setWizardOpen(true)}><Plus size={16} /> {t("nav.addAccount")}</button>
      <Show when={s.session()}>
        {(info) => (
          <p class="muted small">
            {info().display_name}{" "}
            <button type="button" class="link-btn" onClick={() => void s.logout()}>{t("settings.logout")}</button>
          </p>
        )}
      </Show>
      <h3>{t("settings.shortcuts")}</h3>
      <Show when={true}>
        <dl class="shortcuts">
          <For each={SHORTCUTS}>{([k, l]) => (<><dt><kbd>{k}</kbd></dt><dd>{t(l)}</dd></>)}</For>
        </dl>
      </Show>
    </section>
  );
}
