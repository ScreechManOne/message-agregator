import { createResource, Show } from "solid-js";
import { appInfo } from "./api";

export default function App() {
  const [info] = createResource(appInfo);

  return (
    <main class="welcome">
      <section class="card">
        <h1>{info()?.name ?? "Мост"}</h1>
        <p class="secondary">Почта и мессенджеры в одном окне.</p>
        <Show when={info()}>
          {(app) => <p class="version">Версия {app().version}</p>}
        </Show>
      </section>
    </main>
  );
}
