import { For } from "solid-js";
import type { Metric } from "../bindings/types";
import { BackLink } from "../components/BackLink";
import { t, type Key } from "../i18n";

const METRICS: Metric[] = [
  "first_response_time", "resolution_time", "conversations_by_channel", "operator_load",
  "first_contact_resolution", "sla_breaches", "calls", "customer_rating",
];

/** Stub: the dashboard is not built yet (concept sections 4.8 and 7.5). */
export function Analytics() {
  return (
    <section class="page">
      <BackLink />
      <h1>{t("analytics.title")}</h1>
      <p class="lead">{t("analytics.lead")}</p>
      <div class="metric-grid">
        <For each={METRICS}>
          {(m) => (
            <div class="metric-card" data-metric={m}>
              <span class="muted small">{t(`metric.${m}` as Key)}</span>
              <strong>—</strong>
              <span class="muted small">{t("analytics.noData")}</span>
            </div>
          )}
        </For>
      </div>
    </section>
  );
}
