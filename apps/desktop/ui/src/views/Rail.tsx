import { For, Show } from "solid-js";
import { ChartColumn, Inbox, Moon, Plus, Settings, Sun, UserRoundCheck } from "lucide-solid";
import { Dynamic } from "solid-js/web";
import { t } from "../i18n";
import { SERVICES, serviceKey } from "../services";
import { useStore, type Space } from "../store";
import type { ServiceKind } from "../bindings/types";

export function Rail() {
  const s = useStore();
  const services = () => [...new Set(s.accounts().map((a) => a.service))] as ServiceKind[];
  const goSpace = (sp: Space) => { s.setSpace(sp); s.setServiceFilter(null); };
  const dark = () =>
    s.theme() === "dark" || (s.theme() === "system" && window.matchMedia("(prefers-color-scheme: dark)").matches);
  return (
    <nav class="rail" aria-label={t("nav.services")}>
      <div class="rail-group">
        <RailButton label={t("nav.inbox")} active={s.space() === "inbox" && !s.serviceFilter()} onClick={() => goSpace("inbox")}
          badge={s.conversations().filter((c) => c.unread_count > 0 && !s.isRequest(c)).length}>
          <Inbox size={20} />
        </RailButton>
        <RailButton label={t("nav.requests")} active={s.space() === "requests"} onClick={() => goSpace("requests")} badge={s.requestCount()}>
          <UserRoundCheck size={20} />
        </RailButton>
        <RailButton label={t("nav.analytics")} active={s.space() === "analytics"} onClick={() => goSpace("analytics")}>
          <ChartColumn size={20} />
        </RailButton>
      </div>
      <div class="rail-sep" role="separator" />
      <div class="rail-group grow">
        <For each={services()}>
          {(svc) => (
            <RailButton
              label={t(serviceKey(svc))}
              active={s.space() === "inbox" && s.serviceFilter() === svc}
              onClick={() => { s.setSpace("inbox"); s.setServiceFilter(s.serviceFilter() === svc ? null : svc); }}
            >
              <Dynamic component={SERVICES[svc].icon} size={20} />
            </RailButton>
          )}
        </For>
        <RailButton label={t("nav.addAccount")} onClick={() => s.setWizardOpen(true)}><Plus size={20} /></RailButton>
      </div>
      <div class="rail-group">
        <RailButton label={dark() ? t("settings.theme.light") : t("settings.theme.dark")} onClick={() => s.setTheme(dark() ? "light" : "dark")}>
          <Show when={dark()} fallback={<Moon size={20} />}><Sun size={20} /></Show>
        </RailButton>
        <RailButton label={t("nav.settings")} active={s.space() === "settings"} onClick={() => s.setSpace("settings")}>
          <Settings size={20} />
        </RailButton>
      </div>
    </nav>
  );
}

function RailButton(props: { label: string; active?: boolean; badge?: number; onClick: () => void; children: import("solid-js").JSX.Element }) {
  return (
    <button type="button" class="rail-btn" classList={{ active: props.active }} aria-label={props.label} title={props.label}
      aria-pressed={props.active ?? false} onClick={() => props.onClick()}>
      {props.children}
      <Show when={(props.badge ?? 0) > 0}><span class="rail-badge">{props.badge}</span></Show>
    </button>
  );
}
