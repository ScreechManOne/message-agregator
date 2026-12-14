import { createEffect, For, on, Show } from "solid-js";
import { ArrowLeft, Download, MessagesSquare, PanelRight, Phone, Search, SquareArrowOutUpRight } from "lucide-solid";
import { AudioBar } from "../components/AudioBar";
import { MediaViewer } from "../components/MediaViewer";
import { Avatar } from "../components/Avatar";
import { Composer } from "../components/Composer";
import { MessageBubble } from "../components/MessageBubble";
import { ServiceBadge } from "../components/ServiceBadge";
import type { Message, OutgoingMessage } from "../bindings/types";
import { dayLabel } from "../format";
import { t } from "../i18n";
import { serviceKey } from "../services";
import { useStore } from "../store";

export function ChatView(props: {
  composerRef?: (el: HTMLTextAreaElement) => void;
  narrow: boolean;
  /** Own window: no profile panel and no search. */
  standalone?: boolean;
  onBack?: () => void;
}) {
  const s = useStore();
  let scroller: HTMLDivElement | undefined;

  createEffect(
    on(
      () => [s.messages().length, s.selectedId()],
      () => queueMicrotask(() => { if (scroller) scroller.scrollTop = scroller.scrollHeight; }),
    ),
  );

  const channels = () => {
    const c = s.selected();
    if (!c) return [];
    const same = s.accounts().filter((a) => a.service === c.service);
    return same.length > 0 ? same : s.accounts().filter((a) => a.id === c.account);
  };

  async function send(msg: OutgoingMessage) {
    const c = s.selected();
    if (!c) return;
    try {
      const sent = await s.core.sendMessage(c.id, msg);
      s.setMessages((ms) => [...ms, sent]);
      s.setReplyTo(null);
    } catch (e) {
      s.flash("error", (e as { message?: string }).message ?? String(e));
    }
  }

  async function react(m: Message, emoji: string, present: boolean) {
    const c = s.selected();
    if (!c) return;
    await s.core.react(c.id, m.id, emoji, present);
    const page = await s.core.getTimeline(c.id, null, 50);
    s.setMessages(page.messages);
  }

  async function exportChat() {
    const c = s.selected();
    if (!c) return;
    const r = await s.core.exportChat(c.id, "markdown", `${c.title}.md`);
    s.flash("ok", t("chat.exported", { n: r.message_count }));
  }

  const dayStart = (ts: number) => new Date(ts).setHours(0, 0, 0, 0);

  return (
    <section class="chat-view" aria-label={s.selected()?.title ?? t("chat.pick")}>
      <Show when={s.selected()} fallback={
        <div class="empty-pick">
          <MessagesSquare size={40} />
          <h2>{t("chat.pick")}</h2>
          <p class="small">{t("chat.pickHint")}</p>
        </div>
      }>
        {(c) => (
          <>
            <header class="chat-head">
              <Show when={props.narrow}>
                <button type="button" class="icon-btn" aria-label={t("chat.back")} onClick={() => (props.onBack ? props.onBack() : s.setMobileChatOpen(false))}>
                  <ArrowLeft size={18} />
                </button>
              </Show>
              <Avatar name={c().title} service={c().service} size={36} />
              <div class="head-title">
                <h2>{c().title}</h2>
                <span class="muted small">{t(serviceKey(c().service))} · {s.accountById(c().account)?.label}</span>
              </div>
              <span class="head-badges"><ServiceBadge service={c().service} size={20} /></span>
              <button type="button" class="icon-btn" aria-label={t("chat.call")} title={t("chat.call")}><Phone size={18} /></button>
              <Show when={!props.standalone}>
                <button type="button" class="icon-btn" aria-label={t("chat.search")} title={t("chat.search")} onClick={() => s.setPaletteOpen(true)}><Search size={18} /></button>
              </Show>
              <button type="button" class="icon-btn" aria-label={t("chat.export")} title={t("chat.export")} onClick={() => void exportChat()}><Download size={18} /></button>
              <Show when={s.core.openChatWindow && !props.standalone}>
                <button type="button" class="icon-btn" aria-label={t("chat.openWindow")} title={t("chat.openWindow")} onClick={() => void s.core.openChatWindow?.(c().id, c().title)}>
                  <SquareArrowOutUpRight size={18} />
                </button>
              </Show>
              <Show when={!props.standalone}>
                <button type="button" class="icon-btn" aria-label={t("chat.profile")} aria-pressed={s.showProfile()} title={t("chat.profile")} onClick={() => s.setShowProfile(!s.showProfile())}>
                  <PanelRight size={18} />
                </button>
              </Show>
            </header>
            <Show when={s.isRequest(c())}>
              <div class="request-bar">
                <div>
                  <b>{t("request.title")}</b>
                  <p class="muted small">{t("request.hint")}</p>
                </div>
                <button type="button" class="btn primary" onClick={() => s.accept(c().id)}>{t("request.accept")}</button>
                <button type="button" class="btn" onClick={() => s.ignore(c().id)}>{t("request.ignore")}</button>
              </div>
            </Show>
            <AudioBar />
            <MediaViewer />
            <div class="timeline" ref={scroller} aria-live="polite" aria-busy={s.loadingChat()}>
              <Show when={!s.loadingChat()} fallback={<div class="sk-timeline"><i /><i /><i /></div>}>
                <For each={s.messages()}>
                  {(m, i) => (
                    <>
                      <Show when={i() === 0 || dayStart(s.messages()[i() - 1]!.timestamp) !== dayStart(m.timestamp)}>
                        <div class="day-sep"><span>{dayLabel(m.timestamp)}</span></div>
                      </Show>
                      <MessageBubble
                        message={m}
                        replied={m.reply_to ? s.messages().find((x) => x.id === m.reply_to) : undefined}
                        onReply={(x) => s.setReplyTo(x)}
                        onReact={(x, e, p) => void react(x, e, p)}
                      />
                    </>
                  )}
                </For>
              </Show>
            </div>
            <Show when={!s.isRequest(c())}>
              <Composer
                conversation={c()}
                channels={channels()}
                replyTo={s.replyTo()}
                onCancelReply={() => s.setReplyTo(null)}
                onSend={(m) => void send(m)}
                ref={(el) => props.composerRef?.(el)}
              />
            </Show>
          </>
        )}
      </Show>
    </section>
  );
}
