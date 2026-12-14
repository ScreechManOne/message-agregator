import { For, Show, createResource, createSignal } from "solid-js";
import { Check, Download, FolderOpen, RefreshCw, Trash2 } from "lucide-solid";
import type { CatalogItem, InstalledTheme } from "../bindings/commands";
import { t, type Key } from "../i18n";
import { useStore } from "../store";

const errorText = (e: unknown) => (e as { message?: string })?.message ?? String(e);

/** Settings section: installed themes, the community catalog and a local theme folder. */
export function ThemeBrowser() {
  const s = useStore();
  const themes = s.core.themes;
  const [installed, { refetch: refetchInstalled }] = createResource(() => themes.listInstalled());
  const [catalog, setCatalog] = createSignal<CatalogItem[] | null>(null);
  const [loading, setLoading] = createSignal(false);
  const [busy, setBusy] = createSignal<string | null>(null);
  const [path, setPath] = createSignal("");

  async function guard(id: string, work: () => Promise<unknown>) {
    setBusy(id);
    try {
      await work();
      await refetchInstalled();
    } catch (e) {
      s.flash("error", errorText(e));
    } finally {
      setBusy(null);
    }
  }
  async function browse() {
    setLoading(true);
    try {
      setCatalog(await themes.browse());
    } catch (e) {
      s.flash("error", errorText(e));
    } finally {
      setLoading(false);
    }
  }
  const installedVersion = (id: string) => installed()?.find((x) => x.id === id)?.manifest.version;
  const remove = (id: string) =>
    guard(id, async () => {
      if (s.communityTheme() === id) await s.selectCommunityTheme("");
      await themes.uninstall(id);
    });
  const modes = (m: { modes: string[] }) => m.modes.map((x) => t(`themes.mode.${x}` as Key)).join(", ");

  return (
    <section class="theme-browser" aria-label={t("themes.title")}>
      <h3>{t("themes.title")}</h3>
      <p class="lead small">{t("themes.lead")}</p>

      <h4>{t("themes.installedList")}</h4>
      <ul class="connections">
        <li class="connection">
          <div class="grow">{t("themes.builtin")}</div>
          <button type="button" class="btn" disabled={s.communityTheme() === ""} onClick={() => void s.selectCommunityTheme("")}>
            {s.communityTheme() === "" ? <><Check size={14} /> {t("themes.applied")}</> : t("themes.apply")}
          </button>
        </li>
        <For each={installed()} fallback={<li class="muted small">{t("themes.noneInstalled")}</li>}>
          {(th: InstalledTheme) => (
            <li class="connection" data-theme-id={th.id}>
              <div class="grow">
                <div>{th.manifest.name} <span class="muted small">{th.manifest.version}</span></div>
                <div class="muted small">
                  {t("themes.by", { a: th.manifest.author })} · {t("themes.modes")}: {modes(th.manifest)}
                  {th.source.local_path ? ` · ${t("themes.local")}` : ""}
                </div>
              </div>
              <Show when={th.source.local_path}>
                <button type="button" class="icon-btn" aria-label={t("themes.reload")} title={t("themes.reload")} onClick={() => void s.selectCommunityTheme(th.id)}>
                  <RefreshCw size={16} />
                </button>
              </Show>
              <button type="button" class="icon-btn" aria-label={t("themes.remove")} title={t("themes.remove")} disabled={busy() === th.id} onClick={() => void remove(th.id)}>
                <Trash2 size={16} />
              </button>
              <button type="button" class="btn" disabled={s.communityTheme() === th.id} onClick={() => void s.selectCommunityTheme(th.id)}>
                {s.communityTheme() === th.id ? <><Check size={14} /> {t("themes.applied")}</> : t("themes.apply")}
              </button>
            </li>
          )}
        </For>
      </ul>

      <h4>{t("themes.catalog")}</h4>
      <button type="button" class="btn" disabled={loading()} onClick={() => void browse()}>
        <Download size={14} /> {catalog() ? t("themes.refresh") : t("themes.browse")}
      </button>
      <Show when={loading()}><p class="muted small">{t("themes.loading")}</p></Show>
      <Show when={catalog()}>
        {(items) => (
          <ul class="theme-grid">
            <For each={items()} fallback={<li class="muted small">{t("themes.empty")}</li>}>
              {(item) => (
                <li class="theme-card" data-theme-id={item.id}>
                  <Show when={item.screenshot} fallback={<div class="theme-shot empty-shot" />}>
                    {(src) => <img class="theme-shot" src={src()} alt="" />}
                  </Show>
                  <Show when={item.manifest} fallback={<p class="muted small">{item.repo}: {item.error}</p>}>
                    {(m) => (
                      <>
                        <div><strong>{m().name}</strong> <span class="muted small">{m().version}</span></div>
                        <div class="muted small">{t("themes.by", { a: m().author })} · {modes(m())}</div>
                        <p class="small">{m().description}</p>
                        <button
                          type="button"
                          class="btn"
                          classList={{ primary: installedVersion(item.id) !== m().version }}
                          disabled={busy() === item.id || installedVersion(item.id) === m().version}
                          onClick={() => void guard(item.id, () => themes.install(item.id))}
                        >
                          {installedVersion(item.id) === undefined
                            ? t("themes.install")
                            : installedVersion(item.id) === m().version
                              ? t("themes.installed")
                              : t("themes.update", { v: m().version })}
                        </button>
                      </>
                    )}
                  </Show>
                </li>
              )}
            </For>
          </ul>
        )}
      </Show>

      <h4>{t("themes.localTitle")}</h4>
      <p class="muted small">{t("themes.localHint")}</p>
      <form
        class="theme-local"
        onSubmit={(e) => {
          e.preventDefault();
          if (path().trim()) void guard("local", async () => { const th = await themes.linkLocal(path().trim()); await s.selectCommunityTheme(th.id); });
        }}
      >
        <label class="field grow">
          <span>{t("themes.localPath")}</span>
          <input value={path()} onInput={(e) => setPath(e.currentTarget.value)} placeholder="D:\themes\my-theme" />
        </label>
        <button type="submit" class="btn" disabled={busy() === "local" || !path().trim()}>
          <FolderOpen size={14} /> {t("themes.link")}
        </button>
      </form>
    </section>
  );
}
