import { createSignal, Match, onMount, Show, Switch } from "solid-js";
import { Wizard } from "../components/Wizard";
import { t } from "../i18n";
import { useStore } from "../store";

export function Onboarding() {
  const s = useStore();
  const [stage, setStage] = createSignal<"login" | "connect">("login");
  const [server, setServer] = createSignal(localStorage.getItem("most.server") ?? "");
  const [registering, setRegistering] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  // The build may carry the address of the author's server; what the user typed wins.
  onMount(() => {
    if (server() === "") void s.core.defaultServerUrl().then((url) => server() === "" && setServer(url));
  });
  const [email, setEmail] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [error, setError] = createSignal<string | null>(null);

  async function login(e: Event) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const url = server().trim().replace(/\/+$/, "");
      const input = { server_url: url, email: email().trim(), password: password() };
      const info = registering() ? await s.core.registerServer(input) : await s.core.loginServer(input);
      localStorage.setItem("most.server", url);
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
        <h1>{t("onboard.title")}</h1>
        <Switch>
          <Match when={stage() === "login"}>
            <p class="lead">{t("onboard.lead")}</p>
            <form class="wizard-step" onSubmit={(e) => void login(e)}>
              <label class="field"><span>{t("onboard.server")}</span>
                <input type="url" required placeholder="https://" value={server()} onInput={(e) => setServer(e.currentTarget.value)} /></label>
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
