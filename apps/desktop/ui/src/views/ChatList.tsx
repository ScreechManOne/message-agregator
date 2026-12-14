import { For, Show } from "solid-js";
import { Plus, Search } from "lucide-solid";
import { Dynamic } from "solid-js/web";
import { AccountMenu } from "../components/AccountMenu";
import { SERVICES, serviceKey } from "../services";
import { ChatListItem } from "../components/ChatListItem";
import { t } from "../i18n";
import { useStore } from "../store";

export function ChatList() {
  const s = useStore();
  const sources = () => [...new Set(s.accounts().map((a) => a.service))];
  const unreadInbox = () => s.conversations().filter((c) => c.unread_count > 0 && !s.isRequest(c)).length;
  const folderTabs = () => s.folders().filter((f) => f.id !== "requests");
  return (
    <section class="chat-list" aria-label={t("nav.inbox")}>
      <header class="list-head">
        <div class="head-row">
          <AccountMenu />
          <button type="button" class="search-box grow" onClick={() => s.setPaletteOpen(true)}>
            <Search size={16} />
            <span class="grow">{t("list.search")}</span>
            <kbd>Ctrl K</kbd>
          </button>
          <button type="button" class="icon-btn" aria-label={t("nav.addAccount")} title={t("nav.addAccount")} onClick={() => s.setWizardOpen(true)}>
            <Plus size={20} />
          </button>
        </div>
        <div class="seg" role="tablist">
          <button type="button" role="tab" aria-label={t("nav.inbox")} aria-selected={s.space() === "inbox"} class="seg-btn"
            classList={{ active: s.space() === "inbox" }} onClick={() => { s.setSpace("inbox"); s.setServiceFilter(null); }}>
            {t("nav.inbox")}<Show when={unreadInbox() > 0}><span class="seg-count">{unreadInbox()}</span></Show>
          </button>
          <button type="button" role="tab" aria-label={t("nav.requests")} aria-selected={s.space() === "requests"} class="seg-btn"
            classList={{ active: s.space() === "requests" }} onClick={() => { s.setSpace("requests"); s.setServiceFilter(null); }}>
            {t("nav.requests")}<Show when={s.requestCount() > 0}><span class="seg-count">{s.requestCount()}</span></Show>
          </button>
        </div>
        <Show when={s.space() === "inbox"}>
          <div class="tabs" role="tablist">
            <For each={folderTabs()}>
              {(f) => (
                <button type="button" role="tab" class="tab" classList={{ active: s.folderFilter() === f.id }}
                  aria-selected={s.folderFilter() === f.id} onClick={() => s.setFolderFilter(f.id)}>
                  {f.id === "inbox" ? t("list.all") : f.name}
                </button>
              )}
            </For>
            <button type="button" role="tab" class="tab" classList={{ active: s.unreadOnly() }} aria-selected={s.unreadOnly()}
              onClick={() => s.setUnreadOnly(!s.unreadOnly())}>
              {t("list.unread")}
            </button>
          </div>
          <div class="source-chips" role="group" aria-label={t("nav.services")}>
            <For each={sources()}>
              {(svc) => (
                <button type="button" class="source-chip" classList={{ active: s.serviceFilter() === svc }} aria-pressed={s.serviceFilter() === svc}
                  onClick={() => s.setServiceFilter(s.serviceFilter() === svc ? null : svc)}>
                  <Dynamic component={SERVICES[svc].icon} size={15} />
                  <span>{t(serviceKey(svc))}</span>
                </button>
              )}
            </For>
          </div>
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
