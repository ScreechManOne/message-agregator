import { createEffect, createResource, createSignal, For, Match, onCleanup, Show, Switch } from "solid-js";
import QRCode from "qrcode";
import { CircleCheck, ExternalLink, Info, X } from "lucide-solid";
import type {
  ConnectedAccount,
  CoreError,
  Field,
  LoginSession,
  LoginStep,
  ServiceKind,
} from "../bindings/types";
import type { CoreClient, LoginInput } from "../core/client";
import { t } from "../i18n";
import { ALL_SERVICES, SERVICES, serviceKey } from "../services";
import { ServiceBadge } from "./ServiceBadge";

const inputType = (kind: Field["kind"]) =>
  ({ text: "text", email: "email", phone: "tel", code: "text", password: "password" })[kind];

function QrCode(props: { data: string }) {
  const [svg] = createResource(
    () => props.data,
    (d) => QRCode.toString(d, { type: "svg", margin: 1, color: { dark: "#393e41", light: "#e7e5df" } }),
  );
  // The SVG is generated locally by the `qrcode` library from the data string.
  // eslint-disable-next-line solid/no-innerhtml
  return <div class="qr" role="img" aria-label="QR" innerHTML={svg() ?? ""} />;
}

/** Renders any `LoginStep`. Exported on its own so every step type can be tested. */
export function LoginStepView(props: {
  step: LoginStep;
  busy?: boolean;
  pollMs?: number;
  onSubmit: (input: LoginInput) => void;
  onOpenUrl?: (url: string) => void;
  onDone?: (account: ConnectedAccount) => void;
}) {
  return (
    <Switch>
      <Match when={props.step.type === "user_input" && props.step}>
        {(step) => <InputStep fields={(step() as Extract<LoginStep, { type: "user_input" }>).fields} busy={props.busy} onSubmit={props.onSubmit} />}
      </Match>
      <Match when={props.step.type === "web_login" && props.step}>
        {(step) => {
          const url = () => (step() as Extract<LoginStep, { type: "web_login" }>).url;
          return (
            <div class="wizard-step" data-step="web_login">
              <p class="muted">{t("wizard.webHint")}</p>
              <button class="btn" type="button" onClick={() => (props.onOpenUrl ?? ((u) => window.open(u, "_blank", "noopener")))(url())}>
                <ExternalLink size={16} /> {t("wizard.openLogin")}
              </button>
              <button class="btn primary" type="button" disabled={props.busy} onClick={() => props.onSubmit({})}>
                {t("wizard.webDone")}
              </button>
            </div>
          );
        }}
      </Match>
      <Match when={props.step.type === "display_and_wait" && props.step}>
        {(step) => (
          <DisplayStep
            step={step() as Extract<LoginStep, { type: "display_and_wait" }>}
            pollMs={props.pollMs}
            busy={props.busy}
            onSubmit={props.onSubmit}
          />
        )}
      </Match>
      <Match when={props.step.type === "complete" && props.step}>
        {(step) => {
          const account = () => (step() as Extract<LoginStep, { type: "complete" }>).account;
          return (
            <div class="wizard-step centered" data-step="complete">
              <CircleCheck size={40} class="ok-icon" />
              <h3>{t("wizard.complete")}</h3>
              <p class="muted">{account().label}</p>
              <button class="btn primary" type="button" onClick={() => props.onDone?.(account())}>
                {t("wizard.done")}
              </button>
            </div>
          );
        }}
      </Match>
    </Switch>
  );
}

function InputStep(props: { fields: Field[]; busy?: boolean; onSubmit: (i: LoginInput) => void }) {
  const [values, setValues] = createSignal<LoginInput>({});
  const valid = () => props.fields.every((f) => !f.required || (values()[f.id] ?? "").trim() !== "");
  return (
    <form
      class="wizard-step"
      data-step="user_input"
      onSubmit={(e) => {
        e.preventDefault();
        if (valid()) props.onSubmit(values());
      }}
    >
      <For each={props.fields}>
        {(f) => (
          <label class="field">
            <span>{f.label}</span>
            <input
              name={f.id}
              type={inputType(f.kind)}
              inputmode={f.kind === "code" ? "numeric" : undefined}
              autocomplete={f.kind === "password" ? "current-password" : "off"}
              required={f.required}
              value={values()[f.id] ?? ""}
              onInput={(e) => setValues((v) => ({ ...v, [f.id]: e.currentTarget.value }))}
            />
          </label>
        )}
      </For>
      <button class="btn primary" type="submit" disabled={!valid() || props.busy}>
        {t("wizard.continue")}
      </button>
    </form>
  );
}

function DisplayStep(props: {
  step: Extract<LoginStep, { type: "display_and_wait" }>;
  pollMs?: number;
  busy?: boolean;
  onSubmit: (i: LoginInput) => void;
}) {
  createEffect(() => {
    const ms = props.pollMs ?? 2500;
    if (ms <= 0) return;
    const timer = setInterval(() => {
      if (!props.busy) props.onSubmit({});
    }, ms);
    onCleanup(() => clearInterval(timer));
  });
  return (
    <div class="wizard-step centered" data-step="display_and_wait" data-kind={props.step.kind}>
      <Show
        when={props.step.kind === "qr"}
        fallback={
          <>
            <p class="muted">{t("wizard.codeHint")}</p>
            <div class="login-code">{props.step.data}</div>
          </>
        }
      >
        <p class="muted">{t("wizard.qrHint")}</p>
        <QrCode data={props.step.data} />
      </Show>
      <p class="muted small">{t("wizard.waiting")}</p>
      <button class="btn" type="button" disabled={props.busy} onClick={() => props.onSubmit({})}>
        {t("wizard.continue")}
      </button>
    </div>
  );
}

/** Connection wizard: pick a service, pick a login flow, then walk the steps from the core. */
export function Wizard(props: {
  core: CoreClient;
  initialService?: ServiceKind;
  pollMs?: number;
  onClose: () => void;
  onConnected: (account: ConnectedAccount) => void;
  onOpenUrl?: (url: string) => void;
}) {
  const [service, setService] = createSignal<ServiceKind | null>(props.initialService ?? null);
  const [session, setSession] = createSignal<LoginSession | null>(null);
  const [step, setStep] = createSignal<LoginStep | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);

  const fail = (e: unknown) => {
    const msg = (e as Partial<CoreError>)?.message ?? String(e);
    setError(t("wizard.error", { message: msg }));
  };

  async function start(svc: ServiceKind, flow: string) {
    setBusy(true);
    setError(null);
    try {
      const s = await props.core.startConnect(svc, flow);
      setSession(s);
      setStep(s.step);
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  }

  async function submit(input: LoginInput) {
    const s = session();
    if (!s || busy()) return;
    setBusy(true);
    setError(null);
    try {
      setStep(await props.core.submitLoginStep(s.login, input));
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  }

  // The server knows which flows its bridges offer; the built-in list is the fallback.
  const [offers] = createResource(() => props.core.listServices().catch(() => []));
  const flowsOf = (svc: ServiceKind): { id: string; label: string }[] => {
    const offered = offers()?.find((o) => o.service === svc)?.login_flows;
    if (offered && offered.length > 0) return offered.map((f) => ({ id: f.id, label: f.name }));
    return SERVICES[svc].flows.map((f) => ({ id: f.id, label: t(f.name) }));
  };
  const flows = () => (service() ? flowsOf(service()!) : []);

  return (
    <div class="wizard" role="dialog" aria-modal="true" aria-label={t("wizard.title")}>
      <header class="wizard-head">
        <h2>{t("wizard.title")}</h2>
        <button class="icon-btn" type="button" aria-label={t("wizard.cancel")} onClick={() => props.onClose()}>
          <X size={18} />
        </button>
      </header>
      <Show when={error()}>
        <div class="banner" role="alert"><Info size={16} /> {error()}</div>
      </Show>
      <Switch>
        <Match when={step()}>
          {(s) => (
            <LoginStepView
              step={s()}
              busy={busy()}
              pollMs={props.pollMs}
              onSubmit={(i) => void submit(i)}
              onOpenUrl={props.onOpenUrl}
              onDone={props.onConnected}
            />
          )}
        </Match>
        <Match when={service() === null}>
          <h3 class="wizard-sub">{t("wizard.pickService")}</h3>
          <div class="service-grid">
            <For each={ALL_SERVICES}>
              {(svc) => (
                <button
                  class="service-card"
                  type="button"
                  disabled={!SERVICES[svc].mvp}
                  data-service={svc}
                  onClick={() => {
                    setService(svc);
                    const only = flowsOf(svc);
                    if (only.length === 1) void start(svc, only[0]!.id);
                  }}
                >
                  <ServiceBadge service={svc} size={28} />
                  <span>{t(serviceKey(svc))}</span>
                  <Show when={!SERVICES[svc].mvp}><small>{t("wizard.soon")}</small></Show>
                  <Show when={SERVICES[svc].mvp && SERVICES[svc].business}><small>{t("wizard.business")}</small></Show>
                </button>
              )}
            </For>
          </div>
        </Match>
        <Match when={service()}>
          <h3 class="wizard-sub">{t("wizard.pickFlow")}</h3>
          <div class="flow-list">
            <For each={flows()}>
              {(f) => (
                <button class="btn" type="button" disabled={busy()} onClick={() => void start(service()!, f.id)}>
                  {f.label}
                </button>
              )}
            </For>
          </div>
        </Match>
      </Switch>
    </div>
  );
}
