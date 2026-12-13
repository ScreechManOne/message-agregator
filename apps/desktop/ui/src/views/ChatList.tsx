import { For, Show } from "solid-js";
import { Search } from "lucide-solid";
import { ChatListItem } from "../components/ChatListItem";
import { t } from "../i18n";
import { useStore } from "../store";

export function ChatList() {
  const s = useStore();
  const folderTabs = () => s.folders().filter((f) => f.id !== "requests");
  return (
    <section class="chat-list" aria-label={t("nav.inbox")}>
      <header class="list-head">
        <button type="button" class="search-box" onClick={() => s.setPaletteOpen(true)}>
          <Search size={16} />
          <span class="grow">{t("list.search")}</span>
          <kbd>Ctrl K</kbd>
        </button>
        <Show when={s.space() === "inbox"}>
          <div class="tabs" role="tablist">
            <For each={folderTabs()}>
              {(f) => (
                <button type="button" role="tab" class="tab" classList={{ active: s.folderFilter() === f.id }}
                  aria-selected={s.folderFilter() === f.id} onClick={() => s.setFolderFilter(f.id)}>
                  {f.id === "inbox" ? t("nav.inbox") : f.name}
                </button>
              )}
            </For>
            <button type="button" role="tab" class="tab" classList={{ active: s.unreadOnly() }} aria-selected={s.unreadOnly()}
              onClick={() => s.setUnreadOnly(!s.unreadOnly())}>
              {t("list.unread")}
            </button>
          </div>
        </Show>
        <Show when={s.space() === "requests"}>
          <h2 class="list-title">{t("nav.requests")}</h2>
        </Show>
      </header>
      <Show
        when={!s.loadingList()}
        fallback={
          <ul class="chat-items" aria-busy="true">
            <For each={[1, 2, 3, 4, 5]}>{() => <li class="skeleton-row"><span class="sk-avatar" /><span class="sk-lines"><i /><i /></span></li>}</For>
          </ul>
        }
      >
        <Show
          when={s.visible().length > 0}
          fallback={<p class="empty">{s.space() === "requests" ? t("list.emptyRequests") : t("list.empty")}</p>}
        >
          <ul class="chat-items">
            <For each={s.visible()}>{(c) => <ChatListItem conv={c} />}</For>
          </ul>
        </Show>
      </Show>
    </section>
  );
}
