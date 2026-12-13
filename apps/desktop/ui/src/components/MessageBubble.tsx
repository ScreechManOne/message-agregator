import { createSignal, For, Match, Show, Switch } from "solid-js";
import { Check, CheckCheck, Clock, File as FileIcon, Info, Mic, Phone, Reply } from "lucide-solid";
import type { DeliveryStatus, Message } from "../bindings/types";
import { formatClock, formatSize } from "../format";
import { t } from "../i18n";

const QUICK = ["👍", "❤️", "😂", "🎉"];
const CSP = "default-src 'none'; style-src 'unsafe-inline'; img-src data:";

function StatusMark(props: { status: DeliveryStatus }) {
  return (
    <span class="status" data-status={props.status} title={props.status}>
      <Switch>
        <Match when={props.status === "queued" || props.status === "sending"}><Clock size={12} /></Match>
        <Match when={props.status === "sent"}><Check size={12} /></Match>
        <Match when={props.status === "failed"}><Info size={12} /></Match>
        <Match when={true}><CheckCheck size={12} /></Match>
      </Switch>
    </span>
  );
}

function EmailBody(props: { body: Extract<Message["body"], { type: "email" }> }) {
  const [expanded, setExpanded] = createSignal(false);
  const [asMail, setAsMail] = createSignal(false);
  const long = () => props.body.text.length > 280;
  return (
    <div class="email">
      <div class="email-subject">{props.body.subject}</div>
      <Show
        when={!asMail()}
        fallback={
          // Sandbox without permissions and a CSP that blocks everything but inline CSS and data images.
          <iframe
            class="mail-frame"
            title={props.body.subject}
            sandbox=""
            referrerpolicy="no-referrer"
            srcdoc={`<meta http-equiv="Content-Security-Policy" content="${CSP}"><base target="_blank">${props.body.html ?? ""}`}
          />
        }
      >
        <div class="email-text" classList={{ clamped: long() && !expanded() }}>{props.body.text}</div>
      </Show>
      <div class="email-actions">
        <Show when={long() && !asMail()}>
          <button type="button" class="link-btn" onClick={() => setExpanded(!expanded())}>
            {expanded() ? t("chat.collapse") : t("chat.expand")}
          </button>
        </Show>
        <Show when={props.body.html}>
          <button type="button" class="link-btn" onClick={() => setAsMail(!asMail())}>
            {asMail() ? t("chat.hideMail") : t("chat.showAsMail")}
          </button>
        </Show>
      </div>
    </div>
  );
}

export function MessageBubble(props: {
  message: Message;
  replied?: Message;
  onReply: (m: Message) => void;
  onReact: (m: Message, emoji: string, present: boolean) => void;
  onOpenApp?: () => void;
}) {
  const m = () => props.message;
  const own = () => m().sender.is_self;
  return (
    <Show
      when={m().body.type !== "notice"}
      fallback={
        <div class="notice-row">
          <span class="notice">
            <Phone size={14} /> {(m().body as { text: string }).text}
            <Show when={(m().body as { kind: string }).kind === "incoming_call"}>
              <button type="button" class="link-btn" onClick={() => props.onOpenApp?.()}>{t("chat.openApp")}</button>
            </Show>
          </span>
        </div>
      }
    >
      <div class="msg-row" classList={{ own: own() }} data-message-id={m().id}>
        <div class="bubble-wrap">
          <div class="bubble" classList={{ own: own() }}>
            <Show when={props.replied}>
              {(r) => (
                <div class="quote">
                  <b>{r().sender.display_name}</b>
                  <span>{previewText(r())}</span>
                </div>
              )}
            </Show>
            <Switch>
              <Match when={m().body.type === "text" && (m().body as { text: string }).text}>
                {(txt) => <p class="msg-text">{txt()}</p>}
              </Match>
              <Match when={m().body.type === "email"}>
                <EmailBody body={m().body as Extract<Message["body"], { type: "email" }>} />
              </Match>
              <Match when={m().body.type === "voice"}>
                <p class="msg-text"><Mic size={14} /> {t("chat.voice")}</p>
              </Match>
              <Match when={"attachment" in m().body}>
                <p class="msg-text">
                  <FileIcon size={14} /> {(m().body as { attachment: { name: string; size_bytes: number } }).attachment.name}{" "}
                  <small>{formatSize((m().body as { attachment: { size_bytes: number } }).attachment.size_bytes)}</small>
                </p>
              </Match>
            </Switch>
            <span class="meta">
              <Show when={m().edited}><i>{t("chat.edited")}</i></Show>
              {formatClock(m().timestamp)}
              <Show when={own()}><StatusMark status={m().status} /></Show>
            </span>
          </div>
          <Show when={m().reactions.length > 0}>
            <div class="reactions">
              <For each={m().reactions}>
                {(r) => (
                  <button
                    type="button"
                    class="reaction"
                    classList={{ mine: r.by_me }}
                    aria-pressed={r.by_me}
                    onClick={() => props.onReact(m(), r.emoji, !r.by_me)}
                  >
                    {r.emoji} {r.count}
                  </button>
                )}
              </For>
            </div>
          </Show>
          <div class="bubble-actions">
            <For each={QUICK}>
              {(e) => (
                <button type="button" class="emoji-btn" aria-label={e} onClick={() => props.onReact(m(), e, true)}>
                  {e}
                </button>
              )}
            </For>
            <button type="button" class="icon-btn" aria-label={t("chat.reply")} onClick={() => props.onReply(m())}>
              <Reply size={14} />
            </button>
          </div>
        </div>
      </div>
    </Show>
  );
}

export function previewText(m: Message): string {
  const b = m.body;
  if (b.type === "text" || b.type === "notice") return b.text;
  if (b.type === "email") return b.subject;
  if (b.type === "voice") return t("chat.voice");
  return b.attachment.name;
}
