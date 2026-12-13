import { For, onMount, Show } from "solid-js";
import { Avatar } from "../components/Avatar";
import { formatTime } from "../format";
import { t } from "../i18n";
import { useStore } from "../store";
import { ChatView } from "./ChatView";

/** Mini window for fast answers: unread chats first, then one chat with the composer. */
export function QuickReply() {
  const s = useStore();
  const unread = () => s.conversations().filter((c) => c.unread_count > 0 && !s.isRequest(c)).sort((a, b) => b.last_activity - a.last_activity);
  onMount(() => void s.select(null));
  return (
    <div class="quick">
      <Show
        when={s.selectedId()}
        fallback={
          <section class="chat-list quick-list" aria-label={t("quick.title")}>
            <header class="list-head"><h2 class="list-title">{t("quick.title")}</h2></header>
            <Show when={unread().length > 0} fallback={<p class="empty">{t("quick.empty")}</p>}>
              <ul class="chat-items">
                <For each={unread()}>
                  {(c) => (
                    <li>
                      <button type="button" class="chat-item" onClick={() => void s.select(c.id)}>
                        <Avatar name={c.title} service={c.service} />
                        <span class="chat-main">
                          <span class="chat-top"><span class="chat-title">{c.title}</span><time class="chat-time">{formatTime(c.last_activity)}</time></span>
                          <span class="chat-bottom"><span class="chat-preview">{c.last_message_preview}</span><span class="counter">{c.unread_count}</span></span>
                        </span>
                      </button>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
          </section>
        }
      >
        <ChatView narrow standalone onBack={() => void s.select(null)} />
      </Show>
    </div>
  );
}
