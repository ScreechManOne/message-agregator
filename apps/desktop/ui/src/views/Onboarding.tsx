import { Layers, MessagesSquare, ShieldCheck, Waypoints } from "lucide-solid";
import { createSignal, Match, Show, Switch } from "solid-js";
import { Wizard } from "../components/Wizard";
import { t } from "../i18n";
import { useStore } from "../store";

export function Onboarding() {
  const s = useStore();
  const [stage, setStage] = createSignal<"login" | "connect">("login");
  const [registering, setRegistering] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [email, setEmail] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [error, setError] = createSignal<string | null>(null);

  async function login(e: Event) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      // The server address comes from the build and is never shown or asked for.
      const url = (await s.core.defaultServerUrl()).trim().replace(/\/+$/, "");
      if (url === "") throw { message: t("onboard.noServer") };
      const input = { server_url: url, email: email().trim(), password: password() };
      const info = registering() ? await s.core.registerServer(input) : await s.core.loginServer(input);
      await s.afterLogin(info);
      setStage("connect");
    } catch (err) {
      setError((err as { message?: string }).message ?? String(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <main class="onboarding">
      <div class="card onboarding-card">
        <div class="brand">
          <span class="brand-mark"><Waypoints size={24} /></span>
        </div>
        <h1>{t("onboard.title")}</h1>
        <Switch>
          <Match when={stage() === "login"}>
            <p class="lead">{t("onboard.lead")}</p>
            <ul class="perks">
              <li><Layers size={18} />{t("onboard.perk1")}</li>
              <li><MessagesSquare size={18} />{t("onboard.perk2")}</li>
              <li><ShieldCheck size={18} />{t("onboard.perk3")}</li>
            </ul>
            <form class="wizard-step" onSubmit={(e) => void login(e)}>
              <label class="field"><span>{t("onboard.email")}</span>
                <input type="email" required autocomplete="username" value={email()} onInput={(e) => setEmail(e.currentTarget.value)} /></label>
              <label class="field"><span>{t("onboard.password")}</span>
                <input type="password" required autocomplete={registering() ? "new-password" : "current-password"} minLength={registering() ? 8 : undefined} value={password()} onInput={(e) => setPassword(e.currentTarget.value)} /></label>
              <Show when={error()}><div class="banner" role="alert">{error()}</div></Show>
              <button class="btn primary" type="submit" disabled={busy()}>
                {registering() ? t("onboard.register") : t("onboard.login")}
              </button>
              <button class="link-btn" type="button" onClick={() => { setRegistering(!registering()); setError(null); }}>
                {registering() ? t("onboard.haveAccount") : t("onboard.noAccount")}
              </button>
            </form>
          </Match>
          <Match when={stage() === "connect"}>
            <h3>{t("onboard.connectTitle")}</h3>
            <Wizard
              core={s.core}
              onClose={() => s.finishOnboarding()}
              onConnected={() => { void s.refreshAccounts(); s.finishOnboarding(); }}
            />
            <button class="link-btn" type="button" onClick={() => s.finishOnboarding()}>{t("onboard.skip")}</button>
          </Match>
        </Switch>
      </div>
    </main>
  );
}
