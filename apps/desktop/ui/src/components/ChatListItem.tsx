import { Show } from "solid-js";
import { Archive, Clock, Pin, PinOff } from "lucide-solid";
import type { Conversation } from "../bindings/types";
import { formatTime } from "../format";
import { t } from "../i18n";
import { useStore } from "../store";
import { Avatar } from "./Avatar";

export function ChatListItem(props: { conv: Conversation }) {
  const s = useStore();
  const c = () => props.conv;
  const account = () => s.accountById(c().account);
  const showLabel = () => s.needsAccountLabel(c().service);
  return (
    <li class="chat-item-wrap">
      <button
        type="button"
        class="chat-item"
        classList={{ active: s.selectedId() === c().id, unread: c().unread_count > 0 }}
        aria-current={s.selectedId() === c().id ? "true" : undefined}
        onClick={() => void s.select(c().id)}
      >
        <Avatar name={c().title} service={c().service} />
        <span class="chat-main">
          <span class="chat-top">
            <span class="chat-title">{c().title}</span>
            <Show when={s.isPinned(c())}><Pin size={12} class="pin-mark" /></Show>
            <time class="chat-time">{formatTime(c().last_activity)}</time>
          </span>
          <span class="chat-bottom">
            <span class="chat-preview">{c().last_message_preview}</span>
            <Show when={c().unread_count > 0}><span class="counter">{c().unread_count}</span></Show>
          </span>
          <Show when={showLabel() && account()}>
            {(a) => <span class="account-label" title={a().label}>{a().label}</span>}
          </Show>
        </span>
      </button>
      <span class="chat-actions">
        <button type="button" class="icon-btn" aria-label={s.isPinned(c()) ? t("list.unpin") : t("list.pin")} onClick={() => s.togglePin(c())}>
          <Show when={s.isPinned(c())} fallback={<Pin size={14} />}><PinOff size={14} /></Show>
        </button>
        <button type="button" class="icon-btn" aria-label={t("list.snooze")} onClick={() => s.snooze(c().id)}><Clock size={14} /></button>
        <button type="button" class="icon-btn" aria-label={t("list.archive")} onClick={() => s.archive(c().id)}><Archive size={14} /></button>
      </span>
    </li>
  );
}
