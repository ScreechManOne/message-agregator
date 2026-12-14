import { createEffect, createMemo, createResource, createSignal, For, Show } from "solid-js";
import { Search } from "lucide-solid";
import { ServiceBadge } from "../components/ServiceBadge";
import { t } from "../i18n";
import { useStore } from "../store";
import type { SearchHit } from "../bindings/types";

interface Item { id: string; label: string; run: () => void; service?: import("../bindings/types").ServiceKind; hint?: string }

export function Palette() {
  const s = useStore();
  const [query, setQuery] = createSignal("");
  const [index, setIndex] = createSignal(0);
  const [hits] = createResource(query, (q) => (q.trim().length > 1 ? s.core.search({ text: q, limit: 8 }) : Promise.resolve([] as SearchHit[])));
  let input: HTMLInputElement | undefined;
  createEffect(() => input?.focus());

  const close = () => s.setPaletteOpen(false);
  const commands = (): Item[] => [
    { id: "connect", label: t("palette.connect"), run: () => s.setWizardOpen(true) },
    ...(s.core.openQuickReply ? [{ id: "quick", label: t("palette.quick"), run: () => void s.core.openQuickReply?.() }] : []),
    { id: "dark", label: t("palette.darkTheme"), run: () => s.setTheme("dark") },
    { id: "light", label: t("palette.lightTheme"), run: () => s.setTheme("light") },
    { id: "analytics", label: t("nav.analytics"), run: () => s.setSpace("analytics") },
    { id: "settings", label: t("nav.settings"), run: () => s.setSpace("settings") },
  ];
  const groups = createMemo(() => {
    const q = query().trim().toLowerCase();
    const match = (l: string) => q === "" || l.toLowerCase().includes(q);
    const chats: Item[] = s.conversations().filter((c) => match(c.title)).slice(0, 6).map((c) => ({
      id: `c:${c.id}`, label: c.title, service: c.service,
      run: () => { s.setSpace("inbox"); void s.select(c.id); },
    }));
    const msgs: Item[] = (hits() ?? []).map((h) => ({
      id: `m:${h.message}`, label: h.snippet, service: h.service,
      run: () => { s.setSpace("inbox"); void s.select(h.conversation); },
    }));
    return [
      { title: t("palette.chats"), items: chats },
      { title: t("palette.messages"), items: msgs },
      { title: t("palette.commands"), items: commands().filter((c) => match(c.label)) },
    ].filter((g) => g.items.length > 0);
  });
  const flat = () => groups().flatMap((g) => g.items);
  const run = (it: Item | undefined) => { if (!it) return; close(); it.run(); };

  return (
    <div class="overlay" onClick={close}>
      <div class="palette" role="dialog" aria-modal="true" aria-label={t("palette.placeholder")} onClick={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === "Escape") close();
          else if (e.key === "ArrowDown") { e.preventDefault(); setIndex((i) => Math.min(i + 1, flat().length - 1)); }
          else if (e.key === "ArrowUp") { e.preventDefault(); setIndex((i) => Math.max(i - 1, 0)); }
          else if (e.key === "Enter") run(flat()[index()]);
        }}>
        <div class="palette-input">
          <Search size={18} />
          <input ref={input} placeholder={t("palette.placeholder")} aria-label={t("palette.placeholder")} value={query()}
            onInput={(e) => { setQuery(e.currentTarget.value); setIndex(0); }} />
        </div>
        <div class="palette-list" role="listbox">
          <Show when={flat().length > 0} fallback={<p class="empty">{t("palette.empty")}</p>}>
            <For each={groups()}>
              {(g) => (
                <>
                  <div class="palette-group">{g.title}</div>
                  <For each={g.items}>
                    {(it) => (
                      <button type="button" role="option" class="palette-item" aria-selected={flat()[index()]?.id === it.id}
                        classList={{ active: flat()[index()]?.id === it.id }} onMouseMove={() => setIndex(flat().findIndex((x) => x.id === it.id))}
                        onClick={() => run(it)}>
                        <Show when={it.service}>{(sv) => <ServiceBadge service={sv()} />}</Show>
                        <span class="grow ellipsis">{it.label}</span>
                      </button>
                    )}
                  </For>
                </>
              )}
            </For>
          </Show>
        </div>
      </div>
    </div>
  );
}
