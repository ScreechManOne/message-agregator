import { createMemo, createResource, For, Show } from "solid-js";
import { File as FileIcon } from "lucide-solid";
import { Avatar } from "../components/Avatar";
import { ServiceBadge } from "../components/ServiceBadge";
import { t } from "../i18n";
import { serviceKey } from "../services";
import { useStore } from "../store";

export function ProfilePanel() {
  const s = useStore();
  const [contacts] = createResource(() => s.core.listContacts());
  const contact = createMemo(() => {
    const c = s.selected();
    return c ? contacts()?.find((p) => p.display_name === c.title) : undefined;
  });
  const files = () =>
    s.messages().flatMap((m) => ("attachment" in m.body ? [m.body.attachment] : m.body.type === "email" ? m.body.attachments : []));
  const noteKey = () => `most.note.${s.selectedId()}`;
  return (
    <aside class="profile" aria-label={t("contact.title")}>
      <Show when={s.selected()} fallback={<p class="empty">{t("chat.pick")}</p>}>
        {(c) => (
          <>
            <div class="profile-head">
              <Avatar name={c().title} size={64} />
              <h3>{c().title}</h3>
            </div>
            <h4>{t("contact.accounts")}</h4>
            <ul class="plain-list">
              <li><ServiceBadge service={c().service} /> {t(serviceKey(c().service))} · {s.accountById(c().account)?.label}</li>
              <For each={contact()?.identities.filter((i) => i.account !== c().account)}>
                {(i) => <li><ServiceBadge service={i.service} /> {t(serviceKey(i.service))} · {i.handle}</li>}
              </For>
            </ul>
            <h4>{t("contact.files")}</h4>
            <Show when={files().length > 0} fallback={<p class="muted small">{t("contact.noFiles")}</p>}>
              <ul class="plain-list"><For each={files()}>{(f) => <li><FileIcon size={14} /> {f.name}</li>}</For></ul>
            </Show>
            <h4>{t("contact.note")}</h4>
            <textarea
              class="note"
              placeholder={t("contact.notePlaceholder")}
              aria-label={t("contact.note")}
              value={localStorage.getItem(noteKey()) ?? ""}
              onInput={(e) => localStorage.setItem(noteKey(), e.currentTarget.value)}
            />
          </>
        )}
      </Show>
    </aside>
  );
}
