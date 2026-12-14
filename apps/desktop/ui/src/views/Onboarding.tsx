import { Layers, MessagesSquare, ShieldCheck, Waypoints } from "lucide-solid";
import { createSignal, Match, Show, Switch } from "solid-js";
import { Wizard } from "../components/Wizard";
import { t } from "../i18n";
import { useStore } from "../store";

export function Onboarding() {
  const s = useStore();
  const [stage, setStage] = createSignal<"login" | "connect">("login");
  const [server, setServer] = createSignal("https://most.example.org");
  const [email, setEmail] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [error, setError] = createSignal<string | null>(null);

  async function login(e: Event) {
    e.preventDefault();
    try {
      await s.core.loginServer({ server_url: server(), email: email(), password: password() });
      setStage("connect");
    } catch (err) {
      setError((err as { message?: string }).message ?? String(err));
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
              <label class="field"><span>{t("onboard.server")}</span>
                <input type="url" required value={server()} onInput={(e) => setServer(e.currentTarget.value)} /></label>
              <label class="field"><span>{t("onboard.email")}</span>
                <input type="email" required autocomplete="username" value={email()} onInput={(e) => setEmail(e.currentTarget.value)} /></label>
              <label class="field"><span>{t("onboard.password")}</span>
                <input type="password" required autocomplete="current-password" value={password()} onInput={(e) => setPassword(e.currentTarget.value)} /></label>
              <Show when={error()}><div class="banner" role="alert">{error()}</div></Show>
              <button class="btn primary" type="submit">{t("onboard.login")}</button>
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
